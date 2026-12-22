//! Texts a person types: their limits, comparison without case and the natural order of names.

use icu_normalizer::ComposingNormalizerBorrowed;

/// Why a typed text was refused. The interface says it next to the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TextProblem {
    #[error("must not be empty")]
    Empty,
    #[error("must not be longer than {0} characters")]
    TooLong(usize),
    #[error("must not contain {0:?}")]
    Forbidden(char),
}

/// Two texts with the same key are the same name for a person: `Shop` and `shop`, or an `й`
/// typed as one character and as two.
#[must_use]
pub fn text_key(text: &str) -> String {
    ComposingNormalizerBorrowed::new_nfc()
        .normalize(text)
        .to_lowercase()
}

/// [`text_key`] for search, where `ё` and `е` are one letter as well.
#[must_use]
pub fn search_key(text: &str) -> String {
    text_key(text).replace('ё', "е")
}

/// Checks `text`, trimmed at both ends. The limit counts characters, not bytes.
pub(crate) fn checked_name(
    text: &str,
    max: usize,
    forbidden: &[char],
) -> Result<String, TextProblem> {
    let text = text.trim();
    if text.is_empty() {
        return Err(TextProblem::Empty);
    }
    if let Some(c) = text
        .chars()
        .find(|c| c.is_control() || forbidden.contains(c))
    {
        return Err(TextProblem::Forbidden(c));
    }
    if text.chars().count() > max {
        return Err(TextProblem::TooLong(max));
    }
    Ok(text.to_owned())
}

/// Sorts names the way people count: `Profile 2` before `Profile 10`, letters without case.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct NaturalKey(Vec<Piece>);

/// A number comes before a letter.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Piece {
    /// The digits without leading zeros and how many there were. Comparing the lengths first
    /// compares the values, however long the number is.
    Number {
        length: usize,
        digits: String,
        zeros: usize,
    },
    Letter(char),
}

#[must_use]
pub fn natural_key(text: &str) -> NaturalKey {
    let text = text_key(text);
    let mut rest = text.as_str();
    let mut pieces = Vec::new();
    while let Some(first) = rest.chars().next() {
        if !first.is_ascii_digit() {
            pieces.push(Piece::Letter(first));
            rest = &rest[first.len_utf8()..];
            continue;
        }
        let end = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        let (number, tail) = rest.split_at(end);
        let digits = number.trim_start_matches('0');
        pieces.push(Piece::Number {
            length: digits.len(),
            digits: digits.to_owned(),
            zeros: number.len() - digits.len(),
        });
        rest = tail;
    }
    NaturalKey(pieces)
}
