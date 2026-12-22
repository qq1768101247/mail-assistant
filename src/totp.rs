//! 2FA (TOTP / RFC 6238, HOTP / RFC 4226) verification code generation.
//!
//! Secrets can be entered as raw Base32 (`JBSWY3DPEHPK3PXP`, case-insensitive,
//! spaces / hyphens ignored) or as an `otpauth://totp/...` URI carrying issuer,
//! digits, period and algorithm parameters.

use std::time::{SystemTime, UNIX_EPOCH};

use hmac::{Hmac, Mac};
use percent_encoding::percent_decode_str;
use sha1::Sha1;
use sha2::{Sha256, Sha512};
use url::Url;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum TotpAlgorithm {
    #[default]
    Sha1,
    Sha256,
    Sha512,
}

impl TotpAlgorithm {
    pub fn label(self) -> &'static str {
        match self {
            TotpAlgorithm::Sha1 => "SHA1",
            TotpAlgorithm::Sha256 => "SHA256",
            TotpAlgorithm::Sha512 => "SHA512",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        let normalized: String = name
            .trim()
            .chars()
            .filter(|c| *c != '-' && *c != '_')
            .collect::<String>()
            .to_ascii_uppercase();
        match normalized.as_str() {
            "SHA1" => Some(TotpAlgorithm::Sha1),
            "SHA256" => Some(TotpAlgorithm::Sha256),
            "SHA512" => Some(TotpAlgorithm::Sha512),
            _ => None,
        }
    }
}

/// Parsed TOTP parameters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TotpConfig {
    pub secret: Vec<u8>,
    pub digits: u32,
    pub period: u64,
    pub algorithm: TotpAlgorithm,
    /// Issuer from an `otpauth://` URI (may be empty).
    pub issuer: String,
    /// Account / label from an `otpauth://` URI (may be empty).
    pub account: String,
}

/// Why an input could not be used as a TOTP secret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TotpError {
    EmptySecret,
    InvalidBase32,
    InvalidUri,
    UnsupportedType,
    MissingSecret,
    InvalidDigits,
    InvalidPeriod,
    InvalidAlgorithm,
}

/// Decode RFC 4648 Base32 (A-Z, 2-7). Case-insensitive; spaces, tabs, newlines,
/// hyphens and `=` padding are ignored.
pub fn base32_decode(input: &str) -> Result<Vec<u8>, TotpError> {
    let mut out: Vec<u8> = Vec::with_capacity(input.len() * 5 / 8);
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    let mut seen_padding = false;
    let mut seen_data = false;
    for ch in input.chars() {
        match ch {
            ' ' | '\t' | '\r' | '\n' | '-' => continue,
            '=' => {
                seen_padding = true;
                continue;
            }
            _ => {
                if seen_padding {
                    return Err(TotpError::InvalidBase32);
                }
                let upper = ch.to_ascii_uppercase();
                let value = match upper {
                    'A'..='Z' => upper as u32 - 'A' as u32,
                    '2'..='7' => upper as u32 - '2' as u32 + 26,
                    _ => return Err(TotpError::InvalidBase32),
                };
                seen_data = true;
                buffer = (buffer << 5) | value;
                bits += 5;
                if bits >= 8 {
                    bits -= 8;
                    out.push(((buffer >> bits) & 0xFF) as u8);
                }
            }
        }
    }
    if !seen_data || out.is_empty() {
        return Err(TotpError::EmptySecret);
    }
    Ok(out)
}

/// Parse a Base32 secret or an `otpauth://totp/...` URI.
pub fn parse_totp(input: &str) -> Result<TotpConfig, TotpError> {
    let raw = input.trim();
    if raw.is_empty() {
        return Err(TotpError::EmptySecret);
    }
    let lower = raw.to_ascii_lowercase();
    if lower.starts_with("otpauth:") {
        return parse_otpauth(raw);
    }
    let secret = base32_decode(raw)?;
    Ok(TotpConfig {
        secret,
        digits: 6,
        period: 30,
        algorithm: TotpAlgorithm::Sha1,
        issuer: String::new(),
        account: String::new(),
    })
}

fn parse_otpauth(raw: &str) -> Result<TotpConfig, TotpError> {
    let url = Url::parse(raw).map_err(|_| TotpError::InvalidUri)?;
    if !url.scheme().eq_ignore_ascii_case("otpauth") {
        return Err(TotpError::InvalidUri);
    }
    let kind = url.host_str().unwrap_or_default().to_ascii_lowercase();
    if kind != "totp" {
        return Err(TotpError::UnsupportedType);
    }

    let mut secret_param: Option<String> = None;
    let mut issuer = String::new();
    let mut digits: u32 = 6;
    let mut period: u64 = 30;
    let mut algorithm = TotpAlgorithm::Sha1;
    for (key, value) in url.query_pairs() {
        match key.to_ascii_lowercase().as_str() {
            "secret" => secret_param = Some(value.trim().to_string()),
            "issuer" => issuer = value.trim().to_string(),
            "digits" => {
                digits = value
                    .trim()
                    .parse::<u32>()
                    .map_err(|_| TotpError::InvalidDigits)?;
            }
            "period" => {
                period = value
                    .trim()
                    .parse::<u64>()
                    .map_err(|_| TotpError::InvalidPeriod)?;
            }
            "algorithm" => {
                algorithm = TotpAlgorithm::from_name(&value).ok_or(TotpError::InvalidAlgorithm)?;
            }
            _ => {}
        }
    }
    let secret_param = secret_param.ok_or(TotpError::MissingSecret)?;
    let secret = base32_decode(&secret_param)?;
    if !(4..=10).contains(&digits) {
        return Err(TotpError::InvalidDigits);
    }
    if !(1..=3600).contains(&period) {
        return Err(TotpError::InvalidPeriod);
    }

    let label = percent_decode_str(url.path().trim_start_matches('/'))
        .decode_utf8_lossy()
        .trim()
        .to_string();
    let (label_issuer, account) = match label.split_once(':') {
        Some((left, right)) => (left.trim().to_string(), right.trim().to_string()),
        None => (String::new(), label),
    };
    if issuer.is_empty() {
        issuer = label_issuer;
    }

    Ok(TotpConfig {
        secret,
        digits,
        period,
        algorithm,
        issuer,
        account,
    })
}

fn hmac_bytes(algorithm: TotpAlgorithm, key: &[u8], message: &[u8]) -> Vec<u8> {
    match algorithm {
        TotpAlgorithm::Sha1 => {
            let mut mac = Hmac::<Sha1>::new_from_slice(key).expect("HMAC accepts any key length");
            mac.update(message);
            mac.finalize().into_bytes().to_vec()
        }
        TotpAlgorithm::Sha256 => {
            let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts any key length");
            mac.update(message);
            mac.finalize().into_bytes().to_vec()
        }
        TotpAlgorithm::Sha512 => {
            let mut mac = Hmac::<Sha512>::new_from_slice(key).expect("HMAC accepts any key length");
            mac.update(message);
            mac.finalize().into_bytes().to_vec()
        }
    }
}

/// HOTP (RFC 4226) value for a moving factor / counter.
pub fn hotp(config: &TotpConfig, counter: u64) -> String {
    let digest = hmac_bytes(config.algorithm, &config.secret, &counter.to_be_bytes());
    let offset = (digest[digest.len() - 1] & 0x0F) as usize;
    let binary = ((u32::from(digest[offset]) & 0x7F) << 24)
        | (u32::from(digest[offset + 1]) << 16)
        | (u32::from(digest[offset + 2]) << 8)
        | u32::from(digest[offset + 3]);
    let digits = config.digits.clamp(1, 10);
    let modulo = 10u64.pow(digits);
    let code = u64::from(binary) % modulo;
    format!("{code:0width$}", width = digits as usize)
}

/// TOTP code for a unix timestamp.
pub fn code_at(config: &TotpConfig, unix_time: u64) -> String {
    let period = config.period.max(1);
    hotp(config, unix_time / period)
}

/// A generated code together with its validity window.
#[derive(Clone, Debug, PartialEq)]
pub struct TotpCode {
    pub code: String,
    /// Seconds until the current code expires (1..=period).
    pub remaining: u64,
    pub period: u64,
    /// Fraction of the period already elapsed, `0.0..1.0`.
    pub elapsed_fraction: f32,
}

pub fn code_at_time(config: &TotpConfig, unix_time: u64) -> TotpCode {
    let period = config.period.max(1);
    let remaining = period - (unix_time % period);
    let code = hotp(config, unix_time / period);
    TotpCode {
        code,
        remaining,
        period,
        elapsed_fraction: (period - remaining) as f32 / period as f32,
    }
}

/// Current unix time in seconds.
pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Generate the code valid right now.
pub fn current_code(config: &TotpConfig) -> TotpCode {
    code_at_time(config, now_unix())
}

/// Convenience: parse a Base32 secret / `otpauth://` URI and generate the code
/// valid at `unix_time`.
pub fn code_for_input(input: &str, unix_time: u64) -> Result<TotpCode, TotpError> {
    let config = parse_totp(input)?;
    Ok(code_at_time(&config, unix_time))
}

/// Split a code into two groups for readability: `123456` → `123 456`.
pub fn format_code(code: &str) -> String {
    let chars: Vec<char> = code.chars().collect();
    if chars.len() >= 6 && chars.len().is_multiple_of(2) {
        let mid = chars.len() / 2;
        let left: String = chars[..mid].iter().collect();
        let right: String = chars[mid..].iter().collect();
        format!("{left} {right}")
    } else {
        code.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw_config(secret: &[u8], digits: u32, period: u64, algorithm: TotpAlgorithm) -> TotpConfig {
        TotpConfig {
            secret: secret.to_vec(),
            digits,
            period,
            algorithm,
            issuer: String::new(),
            account: String::new(),
        }
    }

    #[test]
    fn base32_decoding() {
        // "JBSWY3DPEHPK3PXP" → "Hello!\xde\xad\xbe\xef" (10 bytes; reference: node crypto / oathtool).
        let bytes = base32_decode("JBSWY3DPEHPK3PXP").unwrap();
        assert_eq!(bytes, vec![0x48, 0x65, 0x6c, 0x6c, 0x6f, 0x21, 0xde, 0xad, 0xbe, 0xef]);
        // Case-insensitive, spaces / hyphens / padding ignored.
        assert_eq!(base32_decode("jbsw y3dp-ehpk 3pxp").unwrap(), bytes);
        assert_eq!(base32_decode("JBSWY3DPEHPK3PXP====").unwrap(), bytes);
        // RFC 4648 test vector: "foobar" → MZXW6YTBOI======
        assert_eq!(base32_decode("MZXW6YTBOI======").unwrap(), b"foobar");
        assert_eq!(base32_decode("mzxw6ytboi").unwrap(), b"foobar");

        assert_eq!(base32_decode(""), Err(TotpError::EmptySecret));
        assert_eq!(base32_decode("   "), Err(TotpError::EmptySecret));
        assert_eq!(base32_decode("========"), Err(TotpError::EmptySecret));
        assert_eq!(base32_decode("YBKE0189"), Err(TotpError::InvalidBase32));
        assert_eq!(base32_decode("MZXW6===YTBOI"), Err(TotpError::InvalidBase32));
    }

    #[test]
    fn example_secret_known_vectors() {
        // Expected values computed independently with node's crypto (HMAC-SHA1,
        // 6 digits, 30 s period) for the standard example secret JBSWY3DPEHPK3PXP.
        let config = parse_totp("JBSWY3DPEHPK3PXP").unwrap();
        assert_eq!(config.digits, 6);
        assert_eq!(config.period, 30);
        assert_eq!(config.algorithm, TotpAlgorithm::Sha1);
        assert_eq!(config.secret.len(), 10);

        assert_eq!(code_at(&config, 59), "996554");
        assert_eq!(code_at(&config, 1_111_111_109), "071271");
        assert_eq!(code_at(&config, 1_111_111_111), "358462");
        assert_eq!(code_at(&config, 1_234_567_890), "742275");
        assert_eq!(code_at(&config, 1_700_000_000), "324550");

        let at = code_at_time(&config, 1_700_000_000);
        assert_eq!(at.code, "324550");
        assert_eq!(at.remaining, 10);
        assert_eq!(at.period, 30);
        assert!((at.elapsed_fraction - 20.0 / 30.0).abs() < 1e-6);

        let boundary = code_at_time(&config, 1_234_567_890);
        assert_eq!(boundary.remaining, 30);
        assert_eq!(boundary.elapsed_fraction, 0.0);

        let via_input = code_for_input("  jbsw y3dp ehpk 3pxp ", 1_700_000_000).unwrap();
        assert_eq!(via_input.code, "324550");
    }

    #[test]
    fn rfc6238_sha1_vectors() {
        let config = raw_config(b"12345678901234567890", 8, 30, TotpAlgorithm::Sha1);
        let vectors = [
            (59u64, "94287082"),
            (1_111_111_109, "07081804"),
            (1_111_111_111, "14050471"),
            (1_234_567_890, "89005924"),
            (2_000_000_000, "69279037"),
            (20_000_000_000, "65353130"),
        ];
        for (time, expected) in vectors {
            assert_eq!(code_at(&config, time), expected, "T={time}");
        }
    }

    #[test]
    fn rfc6238_sha256_and_sha512_vectors() {
        let sha256 = raw_config(
            b"12345678901234567890123456789012",
            8,
            30,
            TotpAlgorithm::Sha256,
        );
        let vectors256 = [
            (59u64, "46119246"),
            (1_111_111_109, "68084774"),
            (1_111_111_111, "67062674"),
            (1_234_567_890, "91819424"),
            (2_000_000_000, "90698825"),
            (20_000_000_000, "77737706"),
        ];
        for (time, expected) in vectors256 {
            assert_eq!(code_at(&sha256, time), expected, "SHA256 T={time}");
        }

        let sha512 = raw_config(
            b"1234567890123456789012345678901234567890123456789012345678901234",
            8,
            30,
            TotpAlgorithm::Sha512,
        );
        let vectors512 = [
            (59u64, "90693936"),
            (1_111_111_109, "25091201"),
            (1_111_111_111, "99943326"),
            (1_234_567_890, "93441116"),
            (2_000_000_000, "38618901"),
            (20_000_000_000, "47863826"),
        ];
        for (time, expected) in vectors512 {
            assert_eq!(code_at(&sha512, time), expected, "SHA512 T={time}");
        }
    }

    #[test]
    fn otpauth_uri_is_parsed() {
        let uri = "otpauth://totp/GitHub:alice%40example.com?secret=JBSWY3DPEHPK3PXP&issuer=GitHub&digits=6&period=30&algorithm=SHA1";
        let config = parse_totp(uri).unwrap();
        assert_eq!(config.issuer, "GitHub");
        assert_eq!(config.account, "alice@example.com");
        assert_eq!(config.digits, 6);
        assert_eq!(config.period, 30);
        assert_eq!(config.algorithm, TotpAlgorithm::Sha1);
        assert_eq!(code_at(&config, 1_700_000_000), "324550");

        // Custom digits / period / algorithm (SHA256, 8 digits, 60 s).
        let uri = "otpauth://totp/Example:user?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZA&digits=8&period=60&algorithm=SHA256";
        let config = parse_totp(uri).unwrap();
        assert_eq!(config.digits, 8);
        assert_eq!(config.period, 60);
        assert_eq!(config.algorithm, TotpAlgorithm::Sha256);
        // RFC 6238 SHA256 secret (counter 1 → T=59 with period 30, T=119 with period 60).
        assert_eq!(hotp(&config, 1), "46119246");
        assert_eq!(code_at(&config, 119), "46119246");
        assert_eq!(
            hotp(&config, 1),
            code_at(&raw_config(&config.secret, 8, 30, TotpAlgorithm::Sha256), 59)
        );

        // Issuer falls back to the label prefix.
        let uri = "otpauth://totp/Acme:carol?secret=JBSWY3DPEHPK3PXP";
        let config = parse_totp(uri).unwrap();
        assert_eq!(config.issuer, "Acme");
        assert_eq!(config.account, "carol");

        // Uppercase scheme / host are accepted.
        let uri = "OTPAUTH://TOTP/alice?secret=JBSWY3DPEHPK3PXP";
        assert!(parse_totp(uri).is_ok());
    }

    #[test]
    fn invalid_inputs_are_rejected() {
        assert_eq!(parse_totp(""), Err(TotpError::EmptySecret));
        assert_eq!(parse_totp("   "), Err(TotpError::EmptySecret));
        assert_eq!(parse_totp("not-base32!"), Err(TotpError::InvalidBase32));
        assert_eq!(parse_totp("otpauth://hotp/x?secret=JBSWY3DPEHPK3PXP&counter=1"), Err(TotpError::UnsupportedType));
        assert_eq!(parse_totp("otpauth://totp/x?issuer=Acme"), Err(TotpError::MissingSecret));
        assert_eq!(parse_totp("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&digits=12"), Err(TotpError::InvalidDigits));
        assert_eq!(parse_totp("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&digits=abc"), Err(TotpError::InvalidDigits));
        assert_eq!(parse_totp("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&period=0"), Err(TotpError::InvalidPeriod));
        assert_eq!(parse_totp("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&algorithm=MD5"), Err(TotpError::InvalidAlgorithm));
        assert_eq!(parse_totp("otpauth://totp/x?secret=0189"), Err(TotpError::InvalidBase32));
    }

    #[test]
    fn code_formatting_and_digits() {
        assert_eq!(format_code("123456"), "123 456");
        assert_eq!(format_code("12345678"), "1234 5678");
        assert_eq!(format_code("1234567"), "1234567");
        assert_eq!(format_code("1234"), "1234");

        let config = raw_config(&[0x48, 0x65, 0x6c, 0x6c, 0x6f, 0x21, 0xde, 0xad, 0xbe, 0xef], 6, 30, TotpAlgorithm::Sha1);
        assert_eq!(code_at(&config, 59).len(), 6);
        // Leading zeros are preserved ("071271" at T=1111111109).
        assert_eq!(code_at(&config, 1_111_111_109), "071271");

        let eight = raw_config(&[0x48, 0x65, 0x6c, 0x6c, 0x6f, 0x21, 0xde, 0xad, 0xbe, 0xef], 8, 30, TotpAlgorithm::Sha1);
        let code = code_at(&eight, 59);
        assert_eq!(code.len(), 8);
        assert!(code.chars().all(|c| c.is_ascii_digit()));
    }
}
