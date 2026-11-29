//! Small deterministic parser for unambiguous draft follow-ups. It only
//! recognizes account answers and amount corrections; everything else continues
//! through the existing assistant proposal path.

use crate::assistant::{amount_spans, parse_amount};
use crate::models::DraftRow;

#[derive(Debug, Clone)]
pub(crate) struct AmountSpan {
    pub(crate) minor: i64,
    pub(crate) start: usize,
    pub(crate) end: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct TargetHint {
    pub(crate) normalized: String,
    pub(crate) amounts: Vec<i64>,
    pub(crate) ordinal: Option<usize>,
}

#[derive(Debug, Clone)]
pub(crate) struct Correction {
    pub(crate) amount_minor: i64,
    pub(crate) target: TargetHint,
}

pub(crate) fn normalize(text: &str) -> String {
    text.chars()
        .flat_map(|character| {
            let normalized = if character.is_alphanumeric() {
                character.to_lowercase().collect::<String>()
            } else {
                " ".to_string()
            };
            normalized.chars().collect::<Vec<_>>()
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn contains_phrase(haystack: &str, needle: &str) -> bool {
    let haystack = normalize(haystack);
    let needle = normalize(needle);
    !needle.is_empty() && format!(" {haystack} ").contains(&format!(" {needle} "))
}

fn all_amount_spans(text: &str) -> Vec<AmountSpan> {
    let mut spans = amount_spans(text)
        .into_iter()
        .map(|(minor, (start, end))| AmountSpan { minor, start, end })
        .collect::<Vec<_>>();
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if !bytes[index].is_ascii_digit() {
            index += 1;
            continue;
        }
        let start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        let overlaps_currency = spans
            .iter()
            .any(|span| start >= span.start && start < span.end);
        let date_like = (start > 0 && matches!(bytes[start - 1], b'-' | b'/'))
            || (index < bytes.len() && matches!(bytes[index], b'-' | b'/'));
        let ordinal_like = text[index..]
            .get(..2)
            .is_some_and(|suffix| matches!(suffix, "st" | "nd" | "rd" | "th"));
        if overlaps_currency || date_like || ordinal_like {
            continue;
        }
        if let Some((minor, consumed)) = parse_amount(&text[start..]) {
            if minor > 0 && consumed > 0 {
                spans.push(AmountSpan {
                    minor,
                    start,
                    end: start + consumed,
                });
                index = start + consumed;
            }
        }
    }
    spans.sort_by_key(|span| span.start);
    spans
}

fn without_spans(text: &str, spans: &[AmountSpan]) -> String {
    let mut output = String::new();
    let mut cursor = 0;
    for span in spans {
        if span.start < cursor {
            continue;
        }
        output.push_str(&text[cursor..span.start]);
        output.push(' ');
        cursor = span.end;
    }
    output.push_str(&text[cursor..]);
    normalize(&output)
}

fn word_ordinal(normalized: &str) -> Option<usize> {
    normalized.split_whitespace().find_map(|word| match word {
        "first" | "1st" => Some(1),
        "second" | "2nd" => Some(2),
        "third" | "3rd" => Some(3),
        "fourth" | "4th" => Some(4),
        "fifth" | "5th" => Some(5),
        "last" => Some(usize::MAX),
        _ => None,
    })
}

fn choice_ordinal(normalized: &str) -> Option<usize> {
    word_ordinal(normalized).or_else(|| {
        normalized.split_whitespace().find_map(|word| {
            word.parse::<usize>()
                .ok()
                .filter(|value| *value > 0 && *value <= 100)
        })
    })
}

pub(crate) fn correction(text: &str, has_rows: bool) -> Option<Correction> {
    if !has_rows {
        return None;
    }
    let normalized = normalize(text);
    let spans = all_amount_spans(text);
    let last = spans.last()?;
    let strong_marker = [
        "actually",
        "make that",
        "make it",
        "make this",
        "make the",
        "change",
        "change that",
        "change it",
        "change this",
        "change the",
        "update the",
        "correct",
        "instead",
        "should be",
    ]
    .iter()
    .any(|marker| contains_phrase(&normalized, marker));
    let explicit_addition = ["add", "also", "another", "plus"]
        .iter()
        .any(|marker| contains_phrase(&normalized, marker));
    if explicit_addition {
        return None;
    }
    let remainder = without_spans(text, &spans);
    let filler_only = !remainder.is_empty()
        && remainder.split_whitespace().all(|word| {
            matches!(
                word,
                "actually"
                    | "make"
                    | "that"
                    | "it"
                    | "this"
                    | "change"
                    | "update"
                    | "correct"
                    | "to"
                    | "please"
                    | "instead"
                    | "no"
                    | "the"
                    | "one"
                    | "amount"
            )
        });
    if !strong_marker && !filler_only {
        return None;
    }
    let target_amounts = spans
        .iter()
        .take(spans.len().saturating_sub(1))
        .map(|span| span.minor)
        .collect();
    Some(Correction {
        amount_minor: last.minor,
        target: TargetHint {
            ordinal: word_ordinal(&normalized),
            normalized,
            amounts: target_amounts,
        },
    })
}

pub(crate) fn is_explicit_addition(text: &str) -> bool {
    let normalized = normalize(text);
    ["add", "also", "another", "plus"]
        .iter()
        .any(|marker| contains_phrase(&normalized, marker))
}

pub(crate) fn target_matches(hint: &TargetHint, row: &DraftRow) -> bool {
    let name_match = contains_phrase(&hint.normalized, &row.name);
    let amount_match = row
        .amount_minor
        .is_some_and(|amount| hint.amounts.contains(&amount));
    name_match || amount_match
}

pub(crate) fn choice_hint(text: &str) -> TargetHint {
    let normalized = normalize(text);
    TargetHint {
        ordinal: choice_ordinal(&normalized),
        amounts: Vec::new(),
        normalized,
    }
}
