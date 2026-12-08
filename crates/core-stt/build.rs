//! Build the pinned whisper.cpp source and the small C shim around its C API.
//!
//! The source is fetched once per build from a pinned release archive, its
//! SHA-256 is verified, and CMake builds it with explicit release
//! optimisation. Set `WHISPER_CPP_DIR` to an extracted whisper.cpp tree to
//! build offline. No whisper.cpp source or model file is committed.

use std::env;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

const VERSION: &str = "1.9.5";
const ARCHIVE_URL: &str = "https://github.com/ggml-org/whisper.cpp/archive/refs/tags/v1.9.5.tar.gz";
const ARCHIVE_SHA256: &str = "ff1a9053feb509ff9d7729703355541ae9690073a6b1c40eb692c962e0dc1720";

fn main() {
    println!("cargo:rerun-if-changed=src/whisper_shim.cpp");
    println!("cargo:rerun-if-env-changed=WHISPER_CPP_DIR");
    println!("cargo:rustc-env=SF_NATIVE_BUILD=Release");

    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let source = match env::var_os("WHISPER_CPP_DIR") {
        Some(directory) => PathBuf::from(directory),
        None => download_and_extract(&out),
    };
    if !source.join("include/whisper.h").is_file() {
        panic!(
            "whisper.cpp source at {} has no include/whisper.h",
            source.display()
        );
    }

    let target = env::var("TARGET").expect("TARGET");
    // CMake's nested shader generator builds paths longer than the MSVC
    // FileTracker limit when OUT_DIR is deep. Build in a short, unique temp
    // directory instead; the hash keeps debug and release builds apart.
    let output = env::var("OUT_DIR").expect("OUT_DIR");
    let digest = Sha256::digest(output.as_bytes());
    let short_root = env::temp_dir().join(format!("svw-{}", &format!("{digest:x}")[..16]));

    let optimization = if target.contains("msvc") {
        "/O2"
    } else {
        "-O3"
    };
    let mut config = cmake::Config::new(&source);
    config
        .out_dir(&short_root)
        .profile("Release")
        .cflag(optimization)
        .cxxflag(optimization)
        .define("BUILD_SHARED_LIBS", "OFF")
        .define("WHISPER_BUILD_EXAMPLES", "OFF")
        .define("WHISPER_BUILD_TESTS", "OFF")
        .define("WHISPER_BUILD_SERVER", "OFF")
        .define("WHISPER_ALL_WARNINGS", "OFF")
        .define("WHISPER_ALL_WARNINGS_3RD_PARTY", "OFF")
        .define("GGML_NATIVE", "OFF")
        .define("CMAKE_BUILD_TYPE", "Release");
    // OpenMP is available with MSVC and GCC but not with the default Apple
    // clang. It gives a large speed-up to the CPU-side operations of a GPU
    // decode.
    config.define(
        "GGML_OPENMP",
        if target.contains("apple") {
            "OFF"
        } else {
            "ON"
        },
    );

    if cfg!(feature = "vulkan") {
        config.define("GGML_VULKAN", "ON");
        if target.contains("windows") {
            println!("cargo:rerun-if-env-changed=VULKAN_SDK");
            println!("cargo:rustc-link-lib=vulkan-1");
            if let Ok(sdk) = env::var("VULKAN_SDK") {
                println!(
                    "cargo:rustc-link-search=native={}",
                    PathBuf::from(sdk).join("Lib").display()
                );
            }
        }
    } else {
        config.define("GGML_VULKAN", "OFF");
    }

    if cfg!(feature = "metal") && target.contains("apple") {
        config
            .define("GGML_METAL", "ON")
            .define("GGML_METAL_NDEBUG", "ON")
            .define("GGML_METAL_EMBED_LIBRARY", "ON");
    } else {
        config.define("GGML_METAL", "OFF");
    }

    let installed = config.build();
    for directory in [installed.join("lib"), installed.join("build")] {
        println!("cargo:rustc-link-search=native={}", directory.display());
    }

    // Compile the shim without cc's automatic link metadata so the static
    // libraries can be listed dependents-first below.
    cc::Build::new()
        .cpp(true)
        .cargo_metadata(false)
        .file("src/whisper_shim.cpp")
        .include(source.join("include"))
        .include(source.join("ggml/include"))
        .flag_if_supported("-std=c++17")
        .compile("sf_whisper_shim");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=sf_whisper_shim");
    println!("cargo:rustc-link-lib=static=whisper");
    println!("cargo:rustc-link-lib=static=ggml");
    println!("cargo:rustc-link-lib=static=ggml-base");
    println!("cargo:rustc-link-lib=static=ggml-cpu");
    if cfg!(feature = "vulkan") {
        println!("cargo:rustc-link-lib=static=ggml-vulkan");
    }
    if target.contains("apple") {
        // whisper.cpp enables the BLAS backend (Accelerate) on Apple even in
        // the default CPU build. The static archive and framework must be
        // linked by every dependent binary, not only by the Metal build.
        println!("cargo:rustc-link-lib=static=ggml-blas");
        println!("cargo:rustc-link-lib=framework=Accelerate");
    }
    if cfg!(feature = "metal") && target.contains("apple") {
        println!("cargo:rustc-link-lib=static=ggml-metal");
        for framework in ["Foundation", "Metal", "MetalKit"] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
    if target.contains("apple") {
        println!("cargo:rustc-link-lib=dylib=c++");
    } else if target.contains("linux") {
        println!("cargo:rustc-link-lib=dylib=stdc++");
        if target.contains("gnu") {
            println!("cargo:rustc-link-lib=dylib=gomp");
        }
    } else if target.contains("windows") {
        println!("cargo:rustc-link-lib=dylib=advapi32");
        if !target.contains("msvc") {
            println!("cargo:rustc-link-lib=dylib=gomp");
        }
    }
}

fn download_and_extract(out: &Path) -> PathBuf {
    let directory = out.join(format!("whisper.cpp-{VERSION}"));
    if directory.join("include/whisper.h").is_file() {
        return directory;
    }

    let archive = out.join(format!("whisper.cpp-{VERSION}.tar.gz"));
    if !archive.is_file() {
        eprintln!("core-stt: downloading whisper.cpp {VERSION} from a pinned release");
        let mut response = ureq::get(ARCHIVE_URL)
            .call()
            .unwrap_or_else(|error| panic!("download whisper.cpp {VERSION}: {error}"));
        let mut reader = response.body_mut().as_reader();
        let mut bytes = Vec::new();
        reader
            .read_to_end(&mut bytes)
            .unwrap_or_else(|error| panic!("read whisper.cpp archive: {error}"));
        let digest = Sha256::digest(&bytes);
        let actual = format!("{digest:x}");
        assert_eq!(
            actual, ARCHIVE_SHA256,
            "whisper.cpp archive checksum mismatch; the pinned release changed"
        );
        fs::write(&archive, &bytes).expect("write whisper.cpp archive");
    } else {
        let mut bytes = Vec::new();
        File::open(&archive)
            .expect("open cached whisper.cpp archive")
            .read_to_end(&mut bytes)
            .expect("read cached whisper.cpp archive");
        let digest = Sha256::digest(&bytes);
        assert_eq!(
            format!("{digest:x}"),
            ARCHIVE_SHA256,
            "cached whisper.cpp archive checksum mismatch"
        );
    }

    let unpacked = out.join("whisper-src");
    if unpacked.exists() {
        fs::remove_dir_all(&unpacked).expect("clear old whisper.cpp source");
    }
    fs::create_dir_all(&unpacked).expect("create whisper.cpp source directory");
    let decoder = flate2::read::GzDecoder::new(File::open(&archive).expect("open archive"));
    let mut tar = tar::Archive::new(decoder);
    tar.unpack(&unpacked).expect("extract whisper.cpp source");

    if !directory.is_dir() {
        // The archive has one top-level directory; tolerate a name change only
        // when it is unambiguous.
        let mut children: Vec<PathBuf> = fs::read_dir(&unpacked)
            .expect("list extracted source")
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.is_dir())
            .collect();
        if children.len() == 1 {
            fs::rename(children.remove(0), &directory).expect("rename whisper.cpp source");
        }
    }
    directory
}
