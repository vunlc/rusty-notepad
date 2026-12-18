//! Pure text transformations behind the Edit menu: line operations, blank
//! operations and case conversion. These follow the semantics of the
//! corresponding commands in Notepad++ (NppCommands.cpp /
//! ScintillaEditView.cpp), but operate on plain Rust strings so they can be
//! unit-tested without an editor.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortMode {
    LexAsc,
    LexDesc,
    LexAscCaseInsensitive,
    LexDescCaseInsensitive,
    IntAsc,
    IntDesc,
    DecimalDotAsc,
    DecimalDotDesc,
    DecimalCommaAsc,
    DecimalCommaDesc,
    Reverse,
    Random,
    LocaleAsc,
    LocaleDesc,
    LengthAsc,
    LengthDesc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineOp {
    Sort(SortMode),
    RemoveDuplicates,
    RemoveConsecutiveDuplicates,
    RemoveEmpty,
    RemoveEmptyWithBlanks,
    TrimTrailing,
    TrimLeading,
    TrimBoth,
    TabsToSpaces,
    LeadingSpacesToTabs,
    AllSpacesToTabs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaseOp {
    Upper,
    Lower,
    Proper,
    ProperBlend,
    Sentence,
    SentenceBlend,
    Invert,
    Random,
}

/// Apply a line operation to a block of lines (no EOL characters).
pub fn apply_line_op(lines: Vec<String>, op: LineOp, tab_width: usize) -> Vec<String> {
    match op {
        LineOp::Sort(mode) => sort_lines(lines, mode),
        LineOp::RemoveDuplicates => {
            let mut seen = std::collections::HashSet::new();
            lines.into_iter().filter(|l| seen.insert(l.clone())).collect()
        }
        LineOp::RemoveConsecutiveDuplicates => {
            let mut out: Vec<String> = Vec::with_capacity(lines.len());
            for l in lines {
                if out.last() != Some(&l) {
                    out.push(l);
                }
            }
            out
        }
        LineOp::RemoveEmpty => lines.into_iter().filter(|l| !l.is_empty()).collect(),
        LineOp::RemoveEmptyWithBlanks => lines.into_iter().filter(|l| !l.trim().is_empty()).collect(),
        LineOp::TrimTrailing => lines.into_iter().map(|l| trim_blank_end(&l).to_string()).collect(),
        LineOp::TrimLeading => lines.into_iter().map(|l| trim_blank_start(&l).to_string()).collect(),
        LineOp::TrimBoth => lines.into_iter().map(|l| trim_blank_start(trim_blank_end(&l)).to_string()).collect(),
        LineOp::TabsToSpaces => lines.into_iter().map(|l| tabs_to_spaces(&l, tab_width)).collect(),
        LineOp::LeadingSpacesToTabs => lines.into_iter().map(|l| spaces_to_tabs(&l, tab_width, true)).collect(),
        LineOp::AllSpacesToTabs => lines.into_iter().map(|l| spaces_to_tabs(&l, tab_width, false)).collect(),
    }
}

fn is_blank(c: char) -> bool {
    c == ' ' || c == '\t'
}

fn trim_blank_end(s: &str) -> &str {
    s.trim_end_matches(is_blank)
}

fn trim_blank_start(s: &str) -> &str {
    s.trim_start_matches(is_blank)
}

fn sort_lines(mut lines: Vec<String>, mode: SortMode) -> Vec<String> {
    use std::cmp::Ordering;
    // Notepad++ keeps a trailing empty line (from a final EOL) at the end.
    let trailing_empty = lines.len() > 1 && lines.last().map(|l| l.is_empty()).unwrap_or(false);
    if trailing_empty {
        lines.pop();
    }
    match mode {
        SortMode::LexAsc => lines.sort(),
        SortMode::LexDesc => lines.sort_by(|a, b| b.cmp(a)),
        SortMode::LexAscCaseInsensitive => lines.sort_by_key(|a| a.to_lowercase()),
        SortMode::LexDescCaseInsensitive => lines.sort_by(|a, b| b.to_lowercase().cmp(&a.to_lowercase())),
        SortMode::IntAsc | SortMode::IntDesc => {
            // Lines that do not start with a number sort first, keeping order
            // (Notepad++ "Sort Lines As Integers": non numeric lines on top).
            let key = |s: &String| parse_leading_int(s);
            lines.sort_by(|a, b| match (key(a), key(b)) {
                (Some(x), Some(y)) => x.cmp(&y),
                (None, Some(_)) => Ordering::Less,
                (Some(_), None) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            });
            if mode == SortMode::IntDesc {
                lines.reverse();
            }
        }
        SortMode::DecimalDotAsc | SortMode::DecimalDotDesc | SortMode::DecimalCommaAsc | SortMode::DecimalCommaDesc => {
            let comma = matches!(mode, SortMode::DecimalCommaAsc | SortMode::DecimalCommaDesc);
            let key = |s: &String| parse_leading_decimal(s, comma);
            lines.sort_by(|a, b| match (key(a), key(b)) {
                (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(Ordering::Equal),
                (None, Some(_)) => Ordering::Less,
                (Some(_), None) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            });
            if matches!(mode, SortMode::DecimalDotDesc | SortMode::DecimalCommaDesc) {
                lines.reverse();
            }
        }
        SortMode::Reverse => lines.reverse(),
        SortMode::Random => shuffle(&mut lines),
        SortMode::LocaleAsc => lines.sort_by(|a, b| locale_key(a).cmp(&locale_key(b)).then_with(|| a.cmp(b))),
        SortMode::LocaleDesc => lines.sort_by(|a, b| locale_key(b).cmp(&locale_key(a)).then_with(|| b.cmp(a))),
        SortMode::LengthAsc => lines.sort_by_key(|a| a.chars().count()),
        SortMode::LengthDesc => lines.sort_by(|a, b| b.chars().count().cmp(&a.chars().count())),
    }
    if trailing_empty {
        lines.push(String::new());
    }
    lines
}

fn parse_leading_int(s: &str) -> Option<i128> {
    let t = s.trim_start();
    let end = t
        .char_indices()
        .take_while(|(i, c)| c.is_ascii_digit() || (*i == 0 && (*c == '-' || *c == '+')))
        .map(|(i, c)| i + c.len_utf8())
        .last()?;
    t[..end].parse().ok()
}

fn parse_leading_decimal(s: &str, comma: bool) -> Option<f64> {
    let t = s.trim_start();
    let sep = if comma { ',' } else { '.' };
    let mut num = String::new();
    for (i, c) in t.chars().enumerate() {
        if c.is_ascii_digit() || (i == 0 && (c == '-' || c == '+')) {
            num.push(c);
        } else if c == sep && !num.contains('.') {
            num.push('.');
        } else {
            break;
        }
    }
    num.parse().ok()
}

/// Small xorshift PRNG so we do not need the `rand` crate.
fn shuffle<T>(v: &mut [T]) {
    let mut seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E3779B97F4A7C15)
        | 1;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for i in (1..v.len()).rev() {
        let j = (next() % (i as u64 + 1)) as usize;
        v.swap(i, j);
    }
}

pub fn tabs_to_spaces(line: &str, tab_width: usize) -> String {
    let tw = tab_width.max(1);
    let mut out = String::with_capacity(line.len());
    let mut col = 0usize;
    for c in line.chars() {
        if c == '\t' {
            let n = tw - (col % tw);
            out.extend(std::iter::repeat(' ').take(n));
            col += n;
        } else {
            out.push(c);
            col += 1;
        }
    }
    out
}

/// Convert runs of spaces that reach a tab stop into tabs.
pub fn spaces_to_tabs(line: &str, tab_width: usize, leading_only: bool) -> String {
    let tw = tab_width.max(1);
    let expanded = tabs_to_spaces(line, tw);
    let chars: Vec<char> = expanded.chars().collect();
    let lead_end = if leading_only {
        chars.iter().position(|&c| c != ' ').unwrap_or(chars.len())
    } else {
        chars.len()
    };
    let mut out = String::with_capacity(line.len());
    let mut col = 0usize;
    let mut pending_spaces = 0usize;
    for (i, &c) in chars.iter().enumerate() {
        if c == ' ' && i < lead_end {
            pending_spaces += 1;
            col += 1;
            if col % tw == 0 {
                if pending_spaces > 1 {
                    out.push('\t');
                } else {
                    out.push(' ');
                }
                pending_spaces = 0;
            }
        } else {
            out.extend(std::iter::repeat(' ').take(pending_spaces));
            pending_spaces = 0;
            out.push(c);
            col += 1;
        }
    }
    out.extend(std::iter::repeat(' ').take(pending_spaces));
    out
}

/// "Join Lines": joins lines with a single space, like Scintilla's
/// SCI_LINESJOIN used by Notepad++.
pub fn join_lines(lines: &[String]) -> String {
    let mut out = String::new();
    for (i, l) in lines.iter().enumerate() {
        let piece = if i == 0 { trim_blank_end(l) } else { trim_blank_start(trim_blank_end(l)) };
        if piece.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(piece);
    }
    out
}

/// Case conversion (Edit ▸ Convert Case to).
pub fn convert_case(s: &str, op: CaseOp) -> String {
    match op {
        CaseOp::Upper => s.to_uppercase(),
        CaseOp::Lower => s.to_lowercase(),
        CaseOp::Invert => s
            .chars()
            .flat_map(|c| -> Vec<char> {
                if c.is_uppercase() {
                    c.to_lowercase().collect()
                } else if c.is_lowercase() {
                    c.to_uppercase().collect()
                } else {
                    vec![c]
                }
            })
            .collect(),
        CaseOp::Proper | CaseOp::ProperBlend => {
            let blend = op == CaseOp::ProperBlend;
            let mut out = String::with_capacity(s.len());
            let mut prev_is_word = false;
            for c in s.chars() {
                if c.is_alphanumeric() || c == '\'' {
                    if !prev_is_word {
                        out.extend(c.to_uppercase());
                    } else if blend {
                        out.push(c);
                    } else {
                        out.extend(c.to_lowercase());
                    }
                    prev_is_word = true;
                } else {
                    out.push(c);
                    prev_is_word = false;
                }
            }
            out
        }
        CaseOp::Sentence | CaseOp::SentenceBlend => {
            let blend = op == CaseOp::SentenceBlend;
            let mut out = String::with_capacity(s.len());
            let mut start_of_sentence = true;
            for c in s.chars() {
                if c.is_alphabetic() {
                    if start_of_sentence {
                        out.extend(c.to_uppercase());
                        start_of_sentence = false;
                    } else if blend {
                        out.push(c);
                    } else {
                        out.extend(c.to_lowercase());
                    }
                } else {
                    if c == '.' || c == '!' || c == '?' || c == '\n' || c == '\r' {
                        start_of_sentence = true;
                    } else if !c.is_whitespace() && !c.is_ascii_punctuation() {
                        start_of_sentence = false;
                    }
                    out.push(c);
                }
            }
            out
        }
        CaseOp::Random => {
            let mut flags: Vec<bool> = (0..s.chars().count()).map(|i| i % 2 == 0).collect();
            shuffle(&mut flags);
            s.chars()
                .zip(flags)
                .flat_map(|(c, up)| -> Vec<char> {
                    if up {
                        c.to_uppercase().collect()
                    } else {
                        c.to_lowercase().collect()
                    }
                })
                .collect()
        }
    }
}

/// Toggle single-line comments on a block of lines (Ctrl+Q in Notepad++).
/// If every non-blank line is already commented, uncomment; otherwise comment.
pub fn toggle_line_comment(lines: &[String], token: &str) -> Vec<String> {
    let all_commented = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .all(|l| trim_blank_start(l).starts_with(token));
    if all_commented {
        uncomment_lines(lines, token)
    } else {
        comment_lines(lines, token)
    }
}

pub fn comment_lines(lines: &[String], token: &str) -> Vec<String> {
    // Insert the comment token at the minimal indentation of the block.
    let min_indent = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - trim_blank_start(l).len())
        .min()
        .unwrap_or(0);
    lines
        .iter()
        .map(|l| {
            if l.trim().is_empty() {
                l.clone()
            } else {
                format!("{}{} {}", &l[..min_indent], token, &l[min_indent..])
            }
        })
        .collect()
}

pub fn uncomment_lines(lines: &[String], token: &str) -> Vec<String> {
    lines
        .iter()
        .map(|l| {
            let indent = l.len() - trim_blank_start(l).len();
            let rest = &l[indent..];
            if let Some(after) = rest.strip_prefix(token) {
                let after = after.strip_prefix(' ').unwrap_or(after);
                format!("{}{}", &l[..indent], after)
            } else {
                l.clone()
            }
        })
        .collect()
}

/// Column editor "number to insert": produce the sequence of values.
pub fn number_sequence(count: usize, initial: i64, increment: i64, repeat: usize, radix: u32, leading_zeros: bool) -> Vec<String> {
    let repeat = repeat.max(1);
    let raw: Vec<String> = (0..count)
        .map(|i| {
            let v = initial + increment * (i / repeat) as i64;
            to_radix(v, radix)
        })
        .collect();
    if leading_zeros {
        let w = raw.iter().map(|s| s.trim_start_matches('-').len()).max().unwrap_or(0);
        raw.into_iter()
            .map(|s| {
                if let Some(d) = s.strip_prefix('-') {
                    format!("-{:0>w$}", d, w = w)
                } else {
                    format!("{:0>w$}", s, w = w)
                }
            })
            .collect()
    } else {
        let w = raw.iter().map(|s| s.len()).max().unwrap_or(0);
        raw.into_iter().map(|s| format!("{:<w$}", s, w = w)).collect()
    }
}

fn to_radix(v: i64, radix: u32) -> String {
    match radix {
        16 => {
            if v < 0 {
                format!("-{:X}", -v)
            } else {
                format!("{:X}", v)
            }
        }
        8 => {
            if v < 0 {
                format!("-{:o}", -v)
            } else {
                format!("{:o}", v)
            }
        }
        2 => {
            if v < 0 {
                format!("-{:b}", -v)
            } else {
                format!("{:b}", v)
            }
        }
        _ => v.to_string(),
    }
}

/// Collation key for "Sort Lines In Locale Order": case-insensitive and
/// accent-insensitive at the first level, like CompareStringEx.
fn locale_key(s: &str) -> String {
    const FROM: &str = "àáâãäåāăąçćčďèéêëēėęěìíîïīįñńňòóôõöøōőŕřśšşťùúûüūůűųýÿźżž";
    const TO: &str = "aaaaaaaaacccdeeeeeeeeiiiiiinnnoooooooorrsssttuuuuuuuuyyzzz";
    let map: Vec<(char, char)> = FROM.chars().zip(TO.chars()).collect();
    s.chars()
        .flat_map(|c| c.to_lowercase())
        .map(|c| match c {
            'æ' => 'a',
            'œ' => 'o',
            'ß' => 's',
            _ => map.iter().find(|(f, _)| *f == c).map(|(_, t)| *t).unwrap_or(c),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn sorting() {
        assert_eq!(apply_line_op(v(&["b", "a", "C"]), LineOp::Sort(SortMode::LexAsc), 4), v(&["C", "a", "b"]));
        assert_eq!(
            apply_line_op(v(&["b", "a", "C"]), LineOp::Sort(SortMode::LexAscCaseInsensitive), 4),
            v(&["a", "b", "C"])
        );
        assert_eq!(
            apply_line_op(v(&["10", "9", "x", "-1"]), LineOp::Sort(SortMode::IntAsc), 4),
            v(&["x", "-1", "9", "10"])
        );
        assert_eq!(
            apply_line_op(v(&["1,5", "1,25", "0,9"]), LineOp::Sort(SortMode::DecimalCommaDesc), 4),
            v(&["1,5", "1,25", "0,9"])
        );
        // trailing empty line (final EOL) stays last
        assert_eq!(apply_line_op(v(&["b", "a", ""]), LineOp::Sort(SortMode::LexAsc), 4), v(&["a", "b", ""]));
        assert_eq!(apply_line_op(v(&["1", "2", "3"]), LineOp::Sort(SortMode::Reverse), 4), v(&["3", "2", "1"]));
        assert_eq!(apply_line_op(v(&["eb", "Éa", "ea"]), LineOp::Sort(SortMode::LocaleAsc), 4), v(&["ea", "Éa", "eb"]));
        assert_eq!(apply_line_op(v(&["ccc", "a", "bb"]), LineOp::Sort(SortMode::LengthAsc), 4), v(&["a", "bb", "ccc"]));
        assert_eq!(apply_line_op(v(&["ccc", "a", "bb"]), LineOp::Sort(SortMode::LengthDesc), 4), v(&["ccc", "bb", "a"]));
        let mut r = apply_line_op(v(&["1", "2", "3", "4"]), LineOp::Sort(SortMode::Random), 4);
        r.sort();
        assert_eq!(r, v(&["1", "2", "3", "4"]));
    }

    #[test]
    fn duplicates_and_empty() {
        assert_eq!(apply_line_op(v(&["a", "b", "a", "b", "c"]), LineOp::RemoveDuplicates, 4), v(&["a", "b", "c"]));
        assert_eq!(
            apply_line_op(v(&["a", "a", "b", "a"]), LineOp::RemoveConsecutiveDuplicates, 4),
            v(&["a", "b", "a"])
        );
        assert_eq!(apply_line_op(v(&["a", "", " ", "b"]), LineOp::RemoveEmpty, 4), v(&["a", " ", "b"]));
        assert_eq!(apply_line_op(v(&["a", "", " \t", "b"]), LineOp::RemoveEmptyWithBlanks, 4), v(&["a", "b"]));
    }

    #[test]
    fn blanks() {
        assert_eq!(apply_line_op(v(&["  a \t"]), LineOp::TrimTrailing, 4), v(&["  a"]));
        assert_eq!(apply_line_op(v(&["  a \t"]), LineOp::TrimLeading, 4), v(&["a \t"]));
        assert_eq!(apply_line_op(v(&["  a \t"]), LineOp::TrimBoth, 4), v(&["a"]));
        assert_eq!(tabs_to_spaces("a\tb", 4), "a   b");
        assert_eq!(tabs_to_spaces("\t\tx", 2), "    x");
        assert_eq!(spaces_to_tabs("        x  y", 4, true), "\t\tx  y");
        assert_eq!(spaces_to_tabs("ab  cd", 4, false), "ab\tcd");
        assert_eq!(spaces_to_tabs("   x", 4, true), "   x");
    }

    #[test]
    fn join() {
        assert_eq!(join_lines(&v(&["a  ", "  b", "", "c"])), "a b c");
    }

    #[test]
    fn cases() {
        assert_eq!(convert_case("hello World", CaseOp::Upper), "HELLO WORLD");
        assert_eq!(convert_case("hello wORLD", CaseOp::Proper), "Hello World");
        assert_eq!(convert_case("hello wORLD", CaseOp::ProperBlend), "Hello WORLD");
        assert_eq!(convert_case("hELLO. wORLD", CaseOp::Sentence), "Hello. World");
        assert_eq!(convert_case("AbC", CaseOp::Invert), "aBc");
        assert_eq!(convert_case("abcdef", CaseOp::Random).to_lowercase(), "abcdef");
    }

    #[test]
    fn comments() {
        let lines = v(&["  a", "", "    b"]);
        let c = toggle_line_comment(&lines, "//");
        assert_eq!(c, v(&["  // a", "", "  //   b"]));
        assert_eq!(toggle_line_comment(&c, "//"), lines);
    }

    #[test]
    fn number_seq() {
        assert_eq!(number_sequence(3, 1, 1, 1, 10, false), v(&["1", "2", "3"]));
        assert_eq!(number_sequence(4, 8, 1, 2, 10, true), v(&["8", "8", "9", "9"]));
        assert_eq!(number_sequence(3, 9, 1, 1, 10, true), v(&["09", "10", "11"]));
        assert_eq!(number_sequence(2, 255, 1, 1, 16, false), v(&["FF ", "100"]));
    }
}
