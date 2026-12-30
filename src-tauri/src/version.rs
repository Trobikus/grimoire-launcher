//! Versionsvergleich für Release-Tags (gleiche Regeln wie `src/version.ts` in der Oberfläche).
//!
//! Tags wie `v1.2.0`, `1.2`, `ashen-crown-v1.10.3` oder `v2.0.0-beta.1` werden als SemVer gelesen.

use std::cmp::Ordering;

struct Parsed<'a> {
    core: Vec<u64>,
    pre: Option<&'a str>,
}

/// Erste Zifferngruppe `1[.2[.3[.4]]]` samt optionalem `-vorab`-Teil.
fn parse(tag: &str) -> Option<Parsed<'_>> {
    let tag = tag.trim();
    let start = tag.find(|c: char| c.is_ascii_digit())?;
    let rest = &tag[start..];
    let mut core = Vec::new();
    let mut pos = 0;
    loop {
        let digits = rest[pos..].bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            break;
        }
        core.push(rest[pos..pos + digits].parse().ok()?);
        pos += digits;
        let more = core.len() < 4
            && rest[pos..].starts_with('.')
            && rest[pos + 1..].starts_with(|c: char| c.is_ascii_digit());
        if !more {
            break;
        }
        pos += 1;
    }
    let pre = rest[pos..].strip_prefix('-').and_then(|p| {
        let len = p
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
            .count();
        (len > 0).then(|| &p[..len])
    });
    Some(Parsed { core, pre })
}

fn compare_pre(a: Option<&str>, b: Option<&str>) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater, // Release > Vorabversion
        (Some(_), None) => Ordering::Less,
        (Some(a), Some(b)) => {
            let (mut pa, mut pb) = (a.split('.'), b.split('.'));
            loop {
                match (pa.next(), pb.next()) {
                    (None, None) => return Ordering::Equal,
                    (None, Some(_)) => return Ordering::Less,
                    (Some(_), None) => return Ordering::Greater,
                    (Some(x), Some(y)) => {
                        let ord = match (x.parse::<u64>(), y.parse::<u64>()) {
                            (Ok(nx), Ok(ny)) => nx.cmp(&ny),
                            _ => x.cmp(y),
                        };
                        if ord != Ordering::Equal {
                            return ord;
                        }
                    }
                }
            }
        }
    }
}

/// Vergleicht zwei Tags. `None`, wenn einer von beiden keine lesbare Version enthält.
pub fn compare(a: &str, b: &str) -> Option<Ordering> {
    let (pa, pb) = (parse(a)?, parse(b)?);
    for i in 0..pa.core.len().max(pb.core.len()) {
        let (x, y) = (
            pa.core.get(i).copied().unwrap_or(0),
            pb.core.get(i).copied().unwrap_or(0),
        );
        if x != y {
            return Some(x.cmp(&y));
        }
    }
    Some(compare_pre(pa.pre, pb.pre))
}

/// Ist `offered` eindeutig älter als `installed`? Unlesbare Tags gelten nicht als älter.
pub fn is_older(offered: &str, installed: &str) -> bool {
    compare(offered, installed) == Some(Ordering::Less)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_like_semver() {
        assert_eq!(compare("v1.2.0", "1.2"), Some(Ordering::Equal));
        assert_eq!(compare("v1.10.3", "v1.9.9"), Some(Ordering::Greater));
        assert_eq!(compare("ashen-crown-v1.10.3", "v1.10.4"), Some(Ordering::Less));
        assert_eq!(compare("v2.0.0-beta.1", "v2.0.0"), Some(Ordering::Less));
        assert_eq!(compare("v2.0.0-beta.2", "v2.0.0-beta.10"), Some(Ordering::Less));
        assert_eq!(compare("v0.5.0-alpha", "v0.5.0-alpha"), Some(Ordering::Equal));
        assert_eq!(compare("v0.5.0-alpha", "v0.5.0-alpha.1"), Some(Ordering::Less));
        assert_eq!(compare("nightly", "v1.0.0"), None);
    }

    #[test]
    fn only_a_clearly_older_tag_counts_as_downgrade() {
        assert!(is_older("v0.4.7", "v0.4.8"));
        assert!(!is_older("v0.4.8", "v0.4.8"));
        assert!(!is_older("v0.4.9", "v0.4.8"));
        assert!(!is_older("nightly", "v0.4.8"));
        assert!(!is_older("v0.4.7", "latest"));
    }
}
