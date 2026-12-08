// Small C shim over whisper.cpp's C API.
//
// Rust sees only opaque context pointers and plain scalar values, so changes
// to whisper_full_params or whisper_context_params never leak into the Rust
// side. Built by build.rs and linked statically into core-stt.

#include "whisper.h"
#include "ggml-backend.h"

#include <cstddef>
#include <cstdint>

extern "C" {

// True when the build has a GPU or accelerator device. whisper.cpp 1.9.5
// still initialises a context with the CPU backend when use_gpu is set but no
// device exists, so the caller must check this before reporting a GPU backend.
int sf_whisper_gpu_device(void) {
    const size_t count = ggml_backend_dev_count();
    for (size_t index = 0; index < count; ++index) {
        ggml_backend_dev_t device = ggml_backend_dev_get(index);
        if (device == nullptr) {
            continue;
        }
        const enum ggml_backend_dev_type type = ggml_backend_dev_type(device);
        if (type == GGML_BACKEND_DEVICE_TYPE_GPU || type == GGML_BACKEND_DEVICE_TYPE_IGPU
            || type == GGML_BACKEND_DEVICE_TYPE_ACCEL) {
            return 1;
        }
    }
    return 0;
}

// DTW presets understood by sf_whisper_init.
enum sf_dtw_preset {
    SF_DTW_NONE = 0,
    SF_DTW_LARGE_V3 = 1,
    SF_DTW_LARGE_V3_TURBO = 2,
    SF_DTW_TOP_MOST = 3,
};

void * sf_whisper_init(const char * path,
                       int use_gpu,
                       int flash_attn,
                       int dtw_preset) {
    struct whisper_context_params params = whisper_context_default_params();
    params.use_gpu = use_gpu != 0;
    params.flash_attn = flash_attn != 0;
    params.gpu_device = 0;
    if (dtw_preset != SF_DTW_NONE) {
        params.dtw_token_timestamps = true;
        params.dtw_mem_size = 128u * 1024u * 1024u;
        switch (dtw_preset) {
            case SF_DTW_LARGE_V3:
                params.dtw_aheads_preset = WHISPER_AHEADS_LARGE_V3;
                break;
            case SF_DTW_LARGE_V3_TURBO:
                params.dtw_aheads_preset = WHISPER_AHEADS_LARGE_V3_TURBO;
                break;
            default:
                params.dtw_aheads_preset = WHISPER_AHEADS_N_TOP_MOST;
                params.dtw_n_top = 2;
                break;
        }
    }
    return whisper_init_from_file_with_params(path, params);
}

void sf_whisper_free(void * context) {
    whisper_free(static_cast<struct whisper_context *>(context));
}

int sf_whisper_is_multilingual(void * context) {
    return whisper_is_multilingual(static_cast<struct whisper_context *>(context)) ? 1 : 0;
}

int sf_whisper_n_vocab(void * context) {
    return whisper_n_vocab(static_cast<struct whisper_context *>(context));
}

int sf_whisper_n_audio_layer(void * context) {
    return whisper_model_n_audio_layer(static_cast<struct whisper_context *>(context));
}

int sf_whisper_full(void * context,
                    const float * samples,
                    int n_samples,
                    int n_threads,
                    int translate,
                    int no_context,
                    int beam_size,
                    float temperature,
                    float temperature_increment,
                    int suppress_nst,
                    int token_timestamps,
                    int single_segment,
                    const char * language) {
    struct whisper_full_params params = whisper_full_default_params(
        beam_size > 1 ? WHISPER_SAMPLING_BEAM_SEARCH : WHISPER_SAMPLING_GREEDY);
    params.n_threads = n_threads;
    params.translate = translate != 0;
    params.no_context = no_context != 0;
    params.no_timestamps = false;
    params.single_segment = single_segment != 0;
    params.print_special = false;
    params.print_progress = false;
    params.print_realtime = false;
    params.print_timestamps = false;
    params.token_timestamps = token_timestamps != 0;
    params.suppress_nst = suppress_nst != 0;
    params.temperature = temperature;
    params.temperature_inc = temperature_increment;
    params.greedy.best_of = 1;
    params.beam_search.beam_size = beam_size > 1 ? beam_size : 1;
    params.beam_search.patience = 1.0f;
    if (language != nullptr && language[0] != '\0') {
        params.language = language;
        params.detect_language = false;
    } else {
        params.language = nullptr;
        // whisper.cpp 1.9.5 detects the language in the same call when the
        // language is null; setting `detect_language` would make it return
        // after detection without transcribing.
        params.detect_language = false;
    }
    return whisper_full(static_cast<struct whisper_context *>(context),
                        params,
                        samples,
                        n_samples);
}

int sf_whisper_n_segments(void * context) {
    return whisper_full_n_segments(static_cast<struct whisper_context *>(context));
}

int64_t sf_whisper_segment_t0(void * context, int segment) {
    return whisper_full_get_segment_t0(static_cast<struct whisper_context *>(context), segment);
}

int64_t sf_whisper_segment_t1(void * context, int segment) {
    return whisper_full_get_segment_t1(static_cast<struct whisper_context *>(context), segment);
}

const char * sf_whisper_segment_text(void * context, int segment) {
    return whisper_full_get_segment_text(static_cast<struct whisper_context *>(context), segment);
}

float sf_whisper_segment_no_speech(void * context, int segment) {
    return whisper_full_get_segment_no_speech_prob(
        static_cast<struct whisper_context *>(context), segment);
}

int sf_whisper_n_tokens(void * context, int segment) {
    return whisper_full_n_tokens(static_cast<struct whisper_context *>(context), segment);
}

int sf_whisper_token_id(void * context, int segment, int token) {
    return whisper_full_get_token_id(static_cast<struct whisper_context *>(context),
                                     segment,
                                     token);
}

int64_t sf_whisper_token_t0(void * context, int segment, int token) {
    return whisper_full_get_token_t0(static_cast<struct whisper_context *>(context),
                                     segment,
                                     token);
}

int64_t sf_whisper_token_t1(void * context, int segment, int token) {
    return whisper_full_get_token_t1(static_cast<struct whisper_context *>(context),
                                     segment,
                                     token);
}

float sf_whisper_token_p(void * context, int segment, int token) {
    return whisper_full_get_token_p(static_cast<struct whisper_context *>(context),
                                    segment,
                                    token);
}

const char * sf_whisper_token_text(void * context, int segment, int token) {
    return whisper_full_get_token_text(static_cast<struct whisper_context *>(context),
                                       segment,
                                       token);
}

int sf_whisper_token_eot(void * context) {
    return whisper_token_eot(static_cast<struct whisper_context *>(context));
}

int sf_whisper_full_lang_id(void * context) {
    return whisper_full_lang_id(static_cast<struct whisper_context *>(context));
}

const char * sf_whisper_lang_str(int id) {
    return whisper_lang_str(id);
}

} // extern "C"
