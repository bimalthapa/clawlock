//! Cryptographically secure password generation.
//!
//! Ported from the Tauri app, with one fix: indices are chosen by rejection
//! sampling instead of `byte % n`, so every character is equally likely.

use zeroize::Zeroize;

const UPPER: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const LOWER: &[u8] = b"abcdefghijklmnopqrstuvwxyz";
const DIGITS: &[u8] = b"0123456789";
const SYMS: &[u8] = b"!@#$%^&*()_+-=[]{}|;:,.<>?";

pub const MIN_LENGTH: u32 = 8;
pub const MAX_LENGTH: u32 = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GeneratorOptions {
    pub length: u32,
    pub uppercase: bool,
    pub lowercase: bool,
    pub numbers: bool,
    pub symbols: bool,
}

impl Default for GeneratorOptions {
    fn default() -> Self {
        Self {
            length: 20,
            uppercase: true,
            lowercase: true,
            numbers: true,
            symbols: true,
        }
    }
}

/// Source of uniformly distributed indices backed by the OS CSPRNG.
struct SecureIndex {
    buf: [u8; 64],
    pos: usize,
}

impl SecureIndex {
    fn new() -> Result<Self, String> {
        let mut s = Self { buf: [0; 64], pos: 64 };
        s.refill()?;
        Ok(s)
    }

    fn refill(&mut self) -> Result<(), String> {
        orion::util::secure_rand_bytes(&mut self.buf)
            .map_err(|e| format!("Failed to generate random bytes: {}", e))?;
        self.pos = 0;
        Ok(())
    }

    fn next_byte(&mut self) -> Result<u8, String> {
        if self.pos == self.buf.len() {
            self.refill()?;
        }
        let b = self.buf[self.pos];
        self.pos += 1;
        Ok(b)
    }

    /// Uniform index in `0..n` (n must be 1..=256).
    /// Bytes at or above the largest multiple of `n` are rejected, which
    /// removes the bias of a plain `byte % n`.
    fn below(&mut self, n: usize) -> Result<usize, String> {
        debug_assert!((1..=256).contains(&n));
        let limit = 256 - (256 % n);
        loop {
            let b = self.next_byte()? as usize;
            if b < limit {
                return Ok(b % n);
            }
        }
    }
}

impl Drop for SecureIndex {
    fn drop(&mut self) {
        self.buf.zeroize();
    }
}

/// Generate a password. Guarantees at least one character from each selected set.
pub fn generate_password(opts: GeneratorOptions) -> Result<String, String> {
    let mut charset = Vec::new();
    let mut required: Vec<&[u8]> = Vec::new();
    for (enabled, set) in [
        (opts.uppercase, UPPER),
        (opts.lowercase, LOWER),
        (opts.numbers, DIGITS),
        (opts.symbols, SYMS),
    ] {
        if enabled {
            charset.extend_from_slice(set);
            required.push(set);
        }
    }

    if charset.is_empty() {
        return Err("At least one character type must be selected".to_string());
    }
    if !(MIN_LENGTH..=MAX_LENGTH).contains(&opts.length) {
        return Err(format!(
            "Length must be between {} and {}",
            MIN_LENGTH, MAX_LENGTH
        ));
    }

    let length = opts.length as usize;
    let mut rng = SecureIndex::new()?;
    let mut password = Vec::with_capacity(length);

    // At least one character from each required set.
    for set in &required {
        password.push(set[rng.below(set.len())?]);
    }
    // Fill the rest from the full charset.
    while password.len() < length {
        password.push(charset[rng.below(charset.len())?]);
    }
    // Fisher–Yates shuffle so the required characters aren't always first.
    for i in (1..password.len()).rev() {
        let j = rng.below(i + 1)?;
        password.swap(i, j);
    }

    String::from_utf8(password).map_err(|e| format!("Failed to create password string: {}", e))
}

/// Bits of entropy of a password made with `opts`: length × log2(charset size).
/// (The one-from-each-set rule lowers this a hair; it's ignored here.)
pub fn entropy_bits(opts: GeneratorOptions) -> f64 {
    let charset: usize = [
        (opts.uppercase, UPPER.len()),
        (opts.lowercase, LOWER.len()),
        (opts.numbers, DIGITS.len()),
        (opts.symbols, SYMS.len()),
    ]
    .iter()
    .filter(|(on, _)| *on)
    .map(|(_, n)| n)
    .sum();
    if charset == 0 {
        return 0.0;
    }
    opts.length as f64 * (charset as f64).log2()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strength {
    Weak,
    Fair,
    Strong,
    VeryStrong,
}

impl Strength {
    pub fn from_bits(bits: f64) -> Self {
        match bits {
            b if b < 50.0 => Strength::Weak,
            b if b < 75.0 => Strength::Fair,
            b if b < 100.0 => Strength::Strong,
            _ => Strength::VeryStrong,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Strength::Weak => "Weak",
            Strength::Fair => "Fair",
            Strength::Strong => "Strong",
            Strength::VeryStrong => "Very strong",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(length: u32, upper: bool, lower: bool, numbers: bool, symbols: bool) -> GeneratorOptions {
        GeneratorOptions { length, uppercase: upper, lowercase: lower, numbers, symbols }
    }

    #[test]
    fn entropy_is_length_times_log2_of_charset() {
        // 26 lowercase letters: log2(26) ≈ 4.70 bits each.
        assert!((entropy_bits(opts(10, false, true, false, false)) - 47.0).abs() < 0.1);
        // All four sets: 26+26+10+26 = 88 characters, ≈ 6.46 bits each.
        assert!((entropy_bits(opts(20, true, true, true, true)) - 129.2).abs() < 0.1);
        assert_eq!(entropy_bits(opts(20, false, false, false, false)), 0.0);
    }

    #[test]
    fn strength_labels() {
        assert_eq!(Strength::from_bits(40.0), Strength::Weak);
        assert_eq!(Strength::from_bits(60.0), Strength::Fair);
        assert_eq!(Strength::from_bits(90.0), Strength::Strong);
        assert_eq!(Strength::from_bits(129.0), Strength::VeryStrong);
        // Default options are "very strong".
        assert_eq!(Strength::from_bits(entropy_bits(GeneratorOptions::default())), Strength::VeryStrong);
    }

    #[test]
    fn respects_length_and_sets() {
        let opts = GeneratorOptions {
            length: 32,
            ..Default::default()
        };
        for _ in 0..50 {
            let pw = generate_password(opts).unwrap();
            assert_eq!(pw.len(), 32);
            assert!(pw.bytes().any(|b| UPPER.contains(&b)));
            assert!(pw.bytes().any(|b| LOWER.contains(&b)));
            assert!(pw.bytes().any(|b| DIGITS.contains(&b)));
            assert!(pw.bytes().any(|b| SYMS.contains(&b)));
        }
    }

    #[test]
    fn only_selected_sets() {
        let opts = GeneratorOptions {
            length: 64,
            uppercase: false,
            lowercase: false,
            numbers: true,
            symbols: false,
        };
        let pw = generate_password(opts).unwrap();
        assert!(pw.bytes().all(|b| b.is_ascii_digit()));
    }

    #[test]
    fn rejects_empty_charset_and_bad_length() {
        let none = GeneratorOptions {
            length: 20,
            uppercase: false,
            lowercase: false,
            numbers: false,
            symbols: false,
        };
        assert!(generate_password(none).is_err());
        let short = GeneratorOptions {
            length: 4,
            ..Default::default()
        };
        assert!(generate_password(short).is_err());
    }

    /// With 10 digits, `byte % 10` over-weights 0–5 by ~4%. Rejection sampling
    /// should give each digit ~10%. Loose bounds keep this test non-flaky.
    #[test]
    fn digits_are_roughly_uniform() {
        let mut rng = SecureIndex::new().unwrap();
        let mut counts = [0u32; 10];
        let n = 200_000;
        for _ in 0..n {
            counts[rng.below(10).unwrap()] += 1;
        }
        for c in counts {
            let share = c as f64 / n as f64;
            assert!((0.095..0.105).contains(&share), "share {share}");
        }
    }
}
