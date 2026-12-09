//! Session tokens and constant-time comparison.
//!
//! The token comes from the operating system CSPRNG and is written only to a
//! per-user bridge file. It is never logged and never placed in a tracked
//! file. Comparison scans both values without an early exit.

/// Generate a 64-character lowercase hex session token from the OS CSPRNG.
pub fn generate_token() -> Result<String, String> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).map_err(|error| format!("CSPRNG unavailable: {error}"))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Constant-time equality for equal-length secrets.
///
/// The loop runs over the longer input and folds every byte difference, so a
/// wrong first character costs the same as a wrong last one.
pub fn constant_time_eq(left: &str, right: &str) -> bool {
    let left = left.as_bytes();
    let right = right.as_bytes();
    let mut difference = (left.len() ^ right.len()) as u64;
    let length = left.len().max(right.len());
    for index in 0..length {
        let a = u64::from(left.get(index).copied().unwrap_or(0));
        let b = u64::from(right.get(index).copied().unwrap_or(0));
        difference |= a ^ b;
    }
    difference == 0
}
