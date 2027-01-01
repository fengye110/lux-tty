//! Is a master password good enough, and a suggestion for one that is.

use tty_lang::t;
use zeroize::Zeroizing;

use crate::Error;
use crate::file::random;

/// Letters, digits and signs, without the ones that look alike: I, l, O, o, 0 and 1.
const SIGNS: &[u8; 64] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnpqrstuvwxyz23456789!#%+-=?@";
/// Six random bits each.
const COUNT: usize = 20;
/// The fewest characters a master password needs.
const LEAST: usize = 8;
/// Guesses, as a power of ten. Each one takes 256 MiB of memory for its whole time, so even a
/// thousand a second is a lot, and then 10^12 are thirty years.
const ENOUGH: f64 = 12.0;

/// Why a password can't be used at all: it is empty or too short.
pub fn too_short(master: &str) -> Option<&'static str> {
    if master.is_empty() {
        return Some("");
    }
    (master.chars().count() < LEAST).then_some(t("Use at least 8 characters"))
}

/// Why a password is a poor choice. The app only warns about this and lets it be used.
pub fn too_easy(master: &str) -> Option<&'static str> {
    if master.is_empty() {
        return None;
    }
    let length = master.chars().count();
    let estimate = zxcvbn::zxcvbn(master, &["lux", "safe", "master"]);
    // Up to twelve characters, the estimate must reach the password's own length; longer
    // passwords keep the 10^12 bar.
    (estimate.guesses_log10() < (length as f64).min(ENOUGH))
        .then_some(t("Too easy to guess. Use a longer or less common password"))
}

/// What is wrong with a master password, for the user. Whoever has the file can try as many as
/// they like, so an easy one is not accepted.
pub fn weakness(master: &str) -> Option<&'static str> {
    too_short(master).or_else(|| too_easy(master))
}

/// Twenty random characters, 120 bits.
pub fn suggest() -> Result<Zeroizing<String>, Error> {
    let bytes = Zeroizing::new(random::<COUNT>()?);
    let mut out = Zeroizing::new(String::with_capacity(COUNT));
    // 64 divides 256, so every character is as likely as any other.
    out.extend(bytes.iter().map(|b| char::from(SIGNS[usize::from(b % 64)])));
    Ok(out)
}
