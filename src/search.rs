//! Find / Replace engine.
//!
//! Re-implements the search modes of Notepad++'s Find/Replace dialog
//! (FindReplaceDlg.cpp): "Normal", "Extended (\n, \r, \t, \0, \x...)" and
//! "Regular expression", with "Match case", "Match whole word only",
//! ". matches newline", wrap-around and in-selection searching. Notepad++
//! uses Boost.Regex (Perl syntax); we use `fancy-regex`, which supports the
//! same Perl constructs (back-references, look-around, lazy quantifiers).
//!
//! All positions are byte offsets into UTF-8 text, which are exactly
//! Scintilla positions since documents are kept in UTF-8.

use fancy_regex::Regex;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum SearchMode {
    #[default]
    Normal,
    Extended,
    Regex,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SearchOptions {
    pub mode: SearchMode,
    pub match_case: bool,
    pub whole_word: bool,
    pub wrap: bool,
    pub dot_matches_newline: bool,
    pub in_selection: bool,
}

#[derive(Debug)]
pub struct Matcher {
    re: Regex,
    mode: SearchMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match {
    pub start: usize,
    pub end: usize,
}

/// Decode Notepad++ "Extended" escapes: \n \r \t \0 \\ \xHH \uHHHH
/// \oNNN (octal) \dNNN (decimal) \bNNNNNNNN (binary).
pub fn unescape_extended(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c != '\\' || i + 1 >= chars.len() {
            out.push(c);
            i += 1;
            continue;
        }
        let e = chars[i + 1];
        let take_digits = |start: usize, n: usize, radix: u32| -> Option<(char, usize)> {
            if start + n > chars.len() {
                return None;
            }
            let digits: String = chars[start..start + n].iter().collect();
            let v = u32::from_str_radix(&digits, radix).ok()?;
            char::from_u32(v).map(|ch| (ch, n))
        };
        let simple = match e {
            'n' => Some('\n'),
            'r' => Some('\r'),
            't' => Some('\t'),
            '0' => Some('\0'),
            '\\' => Some('\\'),
            _ => None,
        };
        if let Some(ch) = simple {
            out.push(ch);
            i += 2;
            continue;
        }
        let numeric = match e {
            'x' => take_digits(i + 2, 2, 16),
            'u' => take_digits(i + 2, 4, 16),
            'o' => take_digits(i + 2, 3, 8),
            'd' => take_digits(i + 2, 3, 10),
            'b' => take_digits(i + 2, 8, 2),
            _ => None,
        };
        if let Some((ch, n)) = numeric {
            out.push(ch);
            i += 2 + n;
        } else {
            out.push('\\');
            out.push(e);
            i += 2;
        }
    }
    out
}

impl Matcher {
    pub fn new(pattern: &str, opts: &SearchOptions) -> Result<Matcher, String> {
        if pattern.is_empty() {
            return Err("Empty search string".into());
        }
        let core = match opts.mode {
            SearchMode::Normal => fancy_regex::escape(pattern).into_owned(),
            SearchMode::Extended => fancy_regex::escape(&unescape_extended(pattern)).into_owned(),
            SearchMode::Regex => pattern.to_string(),
        };
        let mut flags = String::from("(?m");
        if !opts.match_case {
            flags.push('i');
        }
        if opts.mode == SearchMode::Regex && opts.dot_matches_newline {
            flags.push('s');
        }
        flags.push(')');
        let body = if opts.whole_word && opts.mode != SearchMode::Regex {
            format!(r"(?<![\w]){}(?![\w])", core)
        } else {
            format!("(?:{})", core)
        };
        let re = Regex::new(&format!("{}{}", flags, body)).map_err(|e| e.to_string())?;
        Ok(Matcher { re, mode: opts.mode })
    }

    /// First match starting at or after `from` that ends at or before `limit`.
    pub fn find_forward(&self, text: &str, from: usize, limit: usize) -> Option<Match> {
        let mut pos = from.min(text.len());
        while pos <= limit {
            let m = self.re.find_from_pos(text, pos).ok().flatten()?;
            if m.end() > limit {
                return None;
            }
            if m.start() == m.end() && m.start() < from {
                pos = next_char_boundary(text, pos);
                continue;
            }
            return Some(Match { start: m.start(), end: m.end() });
        }
        None
    }

    /// Last match that lies completely within `[floor, before)`.
    pub fn find_backward(&self, text: &str, before: usize, floor: usize) -> Option<Match> {
        let mut last = None;
        for m in self.iter(text, floor, before) {
            if m.end <= before && !(m.start == m.end && m.start == before) {
                last = Some(m);
            }
        }
        last
    }

    /// All non-overlapping matches in `[from, to)`.
    pub fn iter<'a>(&'a self, text: &'a str, from: usize, to: usize) -> impl Iterator<Item = Match> + 'a {
        let mut pos = from.min(text.len());
        let to = to.min(text.len());
        let mut done = false;
        std::iter::from_fn(move || {
            if done || pos > to {
                return None;
            }
            match self.re.find_from_pos(text, pos) {
                Ok(Some(m)) if m.end() <= to && m.start() <= to => {
                    pos = if m.end() == m.start() { next_char_boundary(text, m.end()) } else { m.end() };
                    if m.end() == m.start() && m.start() >= to && to < text.len() {
                        done = true;
                        return None;
                    }
                    Some(Match { start: m.start(), end: m.end() })
                }
                _ => {
                    done = true;
                    None
                }
            }
        })
    }

    /// Does the text in `[start, end)` exactly match the pattern (used by
    /// "Replace" to decide whether the current selection is a hit)?
    pub fn matches_exactly(&self, text: &str, start: usize, end: usize) -> bool {
        matches!(self.find_forward(text, start, text.len()), Some(m) if m.start == start && m.end == end)
    }

    /// Expand the replacement string for one match.
    pub fn expand(&self, text: &str, m: Match, replacement: &str) -> String {
        match self.mode {
            SearchMode::Normal => replacement.to_string(),
            SearchMode::Extended => unescape_extended(replacement),
            SearchMode::Regex => {
                let caps = match self.re.captures_from_pos(text, m.start) {
                    Ok(Some(c)) => c,
                    _ => return replacement.to_string(),
                };
                expand_regex_replacement(replacement, &|i| caps.get(i).map(|g| g.as_str().to_string()))
            }
        }
    }

    /// Replace every match in `[from, to)`; returns the new text of that
    /// range and the number of replacements.
    pub fn replace_all(&self, text: &str, from: usize, to: usize, replacement: &str) -> (Vec<(Match, String)>, usize) {
        let edits: Vec<(Match, String)> = self.iter(text, from, to).map(|m| (m, self.expand(text, m, replacement))).collect();
        let n = edits.len();
        (edits, n)
    }
}

fn next_char_boundary(text: &str, pos: usize) -> usize {
    let mut p = pos + 1;
    while p < text.len() && !text.is_char_boundary(p) {
        p += 1;
    }
    p
}

/// Boost-style format string: `$0` `$&` `$1`..`$99` `${n}` `\1`..`\9`,
/// `\n \r \t \\`, and case conversion `\U \L \E \u \l`.
pub fn expand_regex_replacement(fmt: &str, group: &dyn Fn(usize) -> Option<String>) -> String {
    #[derive(Clone, Copy, PartialEq)]
    enum Case {
        None,
        Upper,
        Lower,
    }
    let mut out = String::new();
    let mut case = Case::None;
    let mut one_shot: Option<bool> = None; // Some(true)=upper next char
    let chars: Vec<char> = fmt.chars().collect();
    let push = |s: &str, out: &mut String, case: Case, one_shot: &mut Option<bool>| {
        for c in s.chars() {
            let c_str: String = if let Some(up) = one_shot.take() {
                if up {
                    c.to_uppercase().collect()
                } else {
                    c.to_lowercase().collect()
                }
            } else {
                match case {
                    Case::Upper => c.to_uppercase().collect(),
                    Case::Lower => c.to_lowercase().collect(),
                    Case::None => c.to_string(),
                }
            };
            out.push_str(&c_str);
        }
    };
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '$' && i + 1 < chars.len() {
            let n = chars[i + 1];
            if n == '&' || n == '0' && !(i + 2 < chars.len() && chars[i + 2].is_ascii_digit()) {
                push(&group(0).unwrap_or_default(), &mut out, case, &mut one_shot);
                i += 2;
                continue;
            }
            if n == '{' {
                if let Some(close) = chars[i + 2..].iter().position(|&x| x == '}') {
                    let num: String = chars[i + 2..i + 2 + close].iter().collect();
                    if let Ok(g) = num.parse::<usize>() {
                        push(&group(g).unwrap_or_default(), &mut out, case, &mut one_shot);
                        i += 3 + close;
                        continue;
                    }
                }
            }
            if n.is_ascii_digit() {
                let mut j = i + 1;
                let mut num = String::new();
                while j < chars.len() && chars[j].is_ascii_digit() && num.len() < 2 {
                    num.push(chars[j]);
                    j += 1;
                }
                let g: usize = num.parse().unwrap_or(0);
                push(&group(g).unwrap_or_default(), &mut out, case, &mut one_shot);
                i = j;
                continue;
            }
            if n == '$' {
                push("$", &mut out, case, &mut one_shot);
                i += 2;
                continue;
            }
        }
        if c == '\\' && i + 1 < chars.len() {
            let n = chars[i + 1];
            i += 2;
            match n {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                '0' => push(&group(0).unwrap_or_default(), &mut out, case, &mut one_shot),
                '1'..='9' => {
                    let g = n.to_digit(10).unwrap() as usize;
                    push(&group(g).unwrap_or_default(), &mut out, case, &mut one_shot);
                }
                'U' => case = Case::Upper,
                'L' => case = Case::Lower,
                'E' => case = Case::None,
                'u' => one_shot = Some(true),
                'l' => one_shot = Some(false),
                other => push(&other.to_string(), &mut out, case, &mut one_shot),
            }
            continue;
        }
        push(&c.to_string(), &mut out, case, &mut one_shot);
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(mode: SearchMode) -> SearchOptions {
        SearchOptions { mode, wrap: true, ..Default::default() }
    }

    #[test]
    fn normal_case_insensitive() {
        let m = Matcher::new("foo.", &opts(SearchMode::Normal)).unwrap();
        let t = "xx FOO. foo.";
        assert_eq!(m.find_forward(t, 0, t.len()), Some(Match { start: 3, end: 7 }));
        assert_eq!(m.find_forward(t, 4, t.len()), Some(Match { start: 8, end: 12 }));
        assert_eq!(m.find_backward(t, t.len(), 0), Some(Match { start: 8, end: 12 }));
        assert_eq!(m.find_backward(t, 8, 0), Some(Match { start: 3, end: 7 }));
    }

    #[test]
    fn match_case_and_whole_word() {
        let mut o = opts(SearchMode::Normal);
        o.match_case = true;
        o.whole_word = true;
        let m = Matcher::new("cat", &o).unwrap();
        let t = "Cat concat cat cats";
        let all: Vec<_> = m.iter(t, 0, t.len()).collect();
        assert_eq!(all, vec![Match { start: 11, end: 14 }]);
    }

    #[test]
    fn extended_escapes() {
        assert_eq!(unescape_extended(r"a\tb\n\x41\u00e9\\"), "a\tb\nAé\\");
        let m = Matcher::new(r"a\r\nb", &opts(SearchMode::Extended)).unwrap();
        assert_eq!(m.find_forward("xa\r\nb", 0, 5), Some(Match { start: 1, end: 5 }));
    }

    #[test]
    fn regex_replace_groups_and_case() {
        let m = Matcher::new(r"(\w+)@(\w+)", &opts(SearchMode::Regex)).unwrap();
        let t = "mail joe@example now";
        let hit = m.find_forward(t, 0, t.len()).unwrap();
        assert_eq!(m.expand(t, hit, r"\2 at $1"), "example at joe");
        assert_eq!(m.expand(t, hit, r"\U$1\E-\u$2"), "JOE-Example");
        assert_eq!(m.expand(t, hit, "[$0]"), "[joe@example]");
    }

    #[test]
    fn regex_multiline_anchors_and_lookaround() {
        let m = Matcher::new(r"^\s+$", &opts(SearchMode::Regex)).unwrap();
        let t = "a\n   \nb";
        assert_eq!(m.find_forward(t, 0, t.len()), Some(Match { start: 2, end: 5 }));
        let m = Matcher::new(r"(?<=\$)\d+", &opts(SearchMode::Regex)).unwrap();
        assert_eq!(m.find_forward("cost $42", 0, 8), Some(Match { start: 6, end: 8 }));
    }

    #[test]
    fn replace_all_counts() {
        let m = Matcher::new("a", &opts(SearchMode::Normal)).unwrap();
        let (edits, n) = m.replace_all("banana", 0, 6, "o");
        assert_eq!(n, 3);
        assert_eq!(edits[0].0, Match { start: 1, end: 2 });
    }

    #[test]
    fn empty_matches_terminate() {
        let m = Matcher::new("x*", &opts(SearchMode::Regex)).unwrap();
        let t = "abé";
        let all: Vec<_> = m.iter(t, 0, t.len()).collect();
        assert!(all.len() <= 4);
    }

    #[test]
    fn invalid_regex_errors() {
        assert!(Matcher::new("(", &opts(SearchMode::Regex)).is_err());
        assert!(Matcher::new("", &opts(SearchMode::Normal)).is_err());
    }
}
