use std::collections::HashSet;

use super::ProfileName;
use crate::text::text_key;

/// `base 1`, `base 2` and so on without end. Names from `taken` are left out, so a second
/// batch continues the first one.
pub fn numbered_names<'a>(
    base: &ProfileName,
    taken: impl IntoIterator<Item = &'a str>,
) -> impl Iterator<Item = ProfileName> {
    let taken: HashSet<String> = taken.into_iter().map(text_key).collect();
    let base = base.clone();
    (1..)
        .map(move |number| base.numbered(number))
        .filter(move |name| !taken.contains(&name.key()))
}

/// The number a name ends with: it tells profiles made in one batch apart. A longer one is a year or
/// a telephone.
#[must_use]
pub fn number_of(name: &ProfileName) -> Option<&str> {
    const LONGEST: usize = 3;
    let name = name.as_str();
    let words = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let number = &name[words.len()..];
    (1..=LONGEST).contains(&number.len()).then_some(number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_short_number_at_the_end_of_a_name_counts() {
        for (name, number) in [
            ("Amazon 12", Some("12")),
            ("Amazon12", Some("12")),
            ("Почта 7", Some("7")),
            ("x 007", Some("007")),
            ("104", Some("104")),
            ("Shop", None),
            ("7 lamps", None),
            ("Date 2026", None),
        ] {
            let name = ProfileName::new(name).unwrap();
            assert_eq!(number_of(&name), number, "{name}");
        }
    }
}
