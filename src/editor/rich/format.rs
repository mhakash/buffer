//! Toggling inline formatting on a range, Notion-style. The block's Markdown is read into
//! characters that each carry their formatting (and link), the range's characters get the mark
//! added (or removed, when all of them have it), and the whole line is written back as clean
//! Markdown: formatting hugs the text (spaces move outside the markers), code stays innermost,
//! nothing crosses a link's edges, literal marker characters are escaped. The shown text never
//! changes; a result that wouldn't read back as intended is refused (the text is left alone).

use std::ops::Range;

use super::inline::{Inline, Marks, link_destination, scan_all, target_url};

/// A mark the toolbar and shortcuts toggle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Bold,
    Italic,
    Strike,
    Code,
}

impl Mark {
    fn get(self, m: &Marks) -> bool {
        match self {
            Mark::Bold => m.bold,
            Mark::Italic => m.italic,
            Mark::Strike => m.strike,
            Mark::Code => m.code,
        }
    }

    fn set(self, m: &mut Marks, on: bool) {
        match self {
            Mark::Bold => m.bold = on,
            Mark::Italic => m.italic = on,
            Mark::Strike => m.strike = on,
            Mark::Code => m.code = on,
        }
    }

    /// Order marks open in when they start together (outer first); code is always innermost.
    const ALL: [Mark; 4] = [Mark::Bold, Mark::Italic, Mark::Strike, Mark::Code];
}

#[derive(Clone, Debug, PartialEq)]
struct Char {
    c: char,
    /// Bold/italic/strike/code (link is `link`).
    marks: Marks,
    link: Option<usize>,
    /// Part of an image: written back as typed.
    raw: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Link {
    url: String,
    /// Written as the bare URL (no label of its own).
    bare: bool,
}

/// A line of inline Markdown as formatted characters.
#[derive(Clone, Debug, PartialEq)]
struct Rich {
    chars: Vec<Char>,
    links: Vec<Link>,
    /// Display byte offset of each char (plus the end).
    offsets: Vec<usize>,
}

fn read(source: &str) -> Rich {
    let inline = Inline::parse(source);
    let (spans, _, images) = scan_all(source);
    let link_spans: Vec<_> = spans.iter().filter(|s| s.marks.link).collect();
    let links = link_spans
        .iter()
        .map(|s| Link {
            url: target_url(source, s),
            bare: s.open.is_empty(),
        })
        .collect();
    let mut chars = Vec::new();
    let mut offsets = Vec::new();
    for (d, c) in inline.display.char_indices() {
        let s = inline.to_source(d, super::inline::Bias::Right);
        let mut marks = inline
            .styles
            .iter()
            .find(|(r, _)| r.contains(&d))
            .map(|(_, m)| *m)
            .unwrap_or_default();
        marks.link = false;
        let link = link_spans
            .iter()
            .position(|span| span.content().contains(&s));
        let raw = images.iter().any(|r| r.contains(&s));
        chars.push(Char {
            c,
            marks,
            link,
            raw,
        });
        offsets.push(d);
    }
    offsets.push(inline.display.len());
    Rich {
        chars,
        links,
        offsets,
    }
}

/// Toggle `mark` on source range `sel` (as `RichTextState::selected_range` gives it): added to
/// all of it unless all of it has it already. Returns the new source and the same text's range
/// in it. Where Markdown can't write the exact result (italic crossing bold inside a word), the
/// change covers the whole words instead. An empty or unchangeable selection gives `None`.
pub fn toggle(source: &str, sel: Range<usize>, mark: Mark) -> Option<(String, Range<usize>)> {
    let inline = Inline::parse(source);
    let range = inline.to_display(sel.start)..inline.to_display(sel.end);
    if range.is_empty() {
        return None;
    }
    let rich = read(source);
    let on = turns_on(&rich, &range, mark);
    let text =
        apply(&rich, &range, mark, on).or_else(|| apply(&rich, &words(&rich, &range), mark, on))?;
    let sel = Inline::parse(&text).to_source_range(range);
    Some((text, sel))
}

/// Characters of `rich` in display range `range`.
fn picked(rich: &Rich, range: &Range<usize>) -> Vec<usize> {
    (0..rich.chars.len())
        .filter(|&i| range.start <= rich.offsets[i] && rich.offsets[i] < range.end)
        .collect()
}

/// Whether toggling adds the mark: unless every (non-space) character already has it.
fn turns_on(rich: &Rich, range: &Range<usize>, mark: Mark) -> bool {
    // Whitespace can't carry emphasis at the edges, so it doesn't decide "all marked".
    let mut deciding = picked(rich, range).into_iter().filter(|&i| {
        let c = &rich.chars[i];
        !(c.c.is_whitespace() && mark != Mark::Code) && !c.raw
    });
    let mut any = false;
    let all = deciding.all(|i| {
        any = true;
        mark.get(&rich.chars[i].marks)
    });
    !any || !all
}

/// `range` grown to whole words.
fn words(rich: &Rich, range: &Range<usize>) -> Range<usize> {
    let ix = picked(rich, range);
    let (Some(&first), Some(&last)) = (ix.first(), ix.last()) else {
        return range.clone();
    };
    let word = |i: usize| rich.chars[i].c.is_alphanumeric();
    let (mut a, mut b) = (first, last + 1);
    while a > 0 && word(a - 1) && word(a) {
        a -= 1;
    }
    while b < rich.chars.len() && word(b - 1) && word(b) {
        b += 1;
    }
    rich.offsets[a]..rich.offsets[b]
}

/// The Markdown with `mark` set to `on` over `range`, if it reads back exactly.
fn apply(rich: &Rich, range: &Range<usize>, mark: Mark, on: bool) -> Option<String> {
    let mut rich = rich.clone();
    let ix = picked(&rich, range);
    if on && mark == Mark::Code && ix.iter().any(|&i| rich.chars[i].c == '`') {
        return None;
    }
    for i in ix {
        if !rich.chars[i].raw {
            mark.set(&mut rich.chars[i].marks, on);
        }
    }
    let text = write(&rich);
    let back = read(&text);
    let same = back.chars.len() == rich.chars.len()
        && back.chars.iter().zip(&rich.chars).all(|(a, b)| {
            let mut want = b.marks;
            if a.c.is_whitespace() {
                // Edge spaces lose emphasis by design.
                want.bold = a.marks.bold;
                want.italic = a.marks.italic;
                want.strike = a.marks.strike;
            }
            a.c == b.c && a.marks == want && a.link.is_some() == b.link.is_some()
        });
    same.then_some(text)
}

/// The Markdown for `rich`.
fn write(rich: &Rich) -> String {
    let mut out = String::new();
    let n = rich.chars.len();
    let mut i = 0;
    while i < n {
        let link = rich.chars[i].link;
        let mut j = i;
        while j < n && rich.chars[j].link == link {
            j += 1;
        }
        let seg = &rich.chars[i..j];
        match link.map(|k| &rich.links[k]) {
            None => write_marked(seg, &mut out),
            Some(l) => {
                let label: String = seg.iter().map(|c| c.c).collect();
                let plain = seg.iter().all(|c| c.marks == Marks::default());
                if l.bare && plain && label == l.url {
                    out.push_str(&l.url);
                } else {
                    out.push('[');
                    write_marked(seg, &mut out);
                    out.push_str("](");
                    out.push_str(&link_destination(&l.url));
                    out.push(')');
                }
            }
        }
        i = j;
    }
    out
}

/// An open mark and the delimiter it was opened with.
struct Open {
    mark: Mark,
    delim: String,
}

/// One run of characters with no link edge inside: markers opened and closed within it.
fn write_marked(seg: &[Char], out: &mut String) {
    // Emphasis can't start or end on whitespace: trim each run's edges.
    let mut marks: Vec<Marks> = seg.iter().map(|c| c.marks).collect();
    for mark in [Mark::Bold, Mark::Italic, Mark::Strike] {
        let mut i = 0;
        while i < seg.len() {
            if !mark.get(&marks[i]) {
                i += 1;
                continue;
            }
            let mut j = i;
            while j < seg.len() && mark.get(&marks[j]) {
                j += 1;
            }
            let (mut a, mut b) = (i, j);
            while a < b && seg[a].c.is_whitespace() {
                mark.set(&mut marks[a], false);
                a += 1;
            }
            while b > a && seg[b - 1].c.is_whitespace() {
                mark.set(&mut marks[b - 1], false);
                b -= 1;
            }
            i = j;
        }
    }
    let run_end = |mark: Mark, from: usize| {
        (from..seg.len())
            .find(|&k| !mark.get(&marks[k]))
            .unwrap_or(seg.len())
    };
    let mut stack: Vec<Open> = Vec::new();
    for i in 0..=seg.len() {
        let want: Vec<Mark> = if i < seg.len() {
            Mark::ALL.into_iter().filter(|m| m.get(&marks[i])).collect()
        } else {
            Vec::new()
        };
        // Close down to the first mark that ends here; code also closes when anything opens.
        let opening = want.iter().any(|m| !stack.iter().any(|o| o.mark == *m));
        let keep = stack
            .iter()
            .position(|o| !want.contains(&o.mark) || (o.mark == Mark::Code && opening))
            .unwrap_or(stack.len());
        while stack.len() > keep {
            let open = stack.pop().unwrap();
            out.push_str(&open.delim);
        }
        if i == seg.len() {
            break;
        }
        // Emphasis can't open on whitespace (it reopens at the next word).
        let ws = seg[i].c.is_whitespace();
        let mut new: Vec<Mark> = want
            .iter()
            .copied()
            .filter(|m| !stack.iter().any(|o| o.mark == *m))
            .filter(|m| !ws || *m == Mark::Code)
            .collect();
        // Longest-running outermost, so they rarely need closing and reopening; code last.
        new.sort_by_key(|m| (*m == Mark::Code, std::cmp::Reverse(run_end(*m, i))));
        for mark in new {
            let end = run_end(mark, i);
            let delim = match mark {
                Mark::Bold => "**".to_string(),
                Mark::Strike => "~~".to_string(),
                Mark::Italic => {
                    // `_` can't open or close inside a word; `*` can, but merges with `**`.
                    let before = out.chars().next_back().is_some_and(char::is_alphanumeric);
                    let after = seg.get(end).is_some_and(|c| c.c.is_alphanumeric());
                    if before || after { "*" } else { "_" }.to_string()
                }
                Mark::Code => {
                    let longest = longest_backtick_run(&seg[i..run_end(Mark::Code, i)]);
                    "`".repeat(longest + 1)
                }
            };
            out.push_str(&delim);
            stack.push(Open { mark, delim });
        }
        let c = &seg[i];
        if c.raw || stack.iter().any(|o| o.mark == Mark::Code) {
            out.push(c.c);
        } else {
            push_escaped(seg, &marks, i, out);
        }
    }
}

fn longest_backtick_run(chars: &[Char]) -> usize {
    let (mut best, mut run) = (0, 0);
    for c in chars {
        run = if c.c == '`' { run + 1 } else { 0 };
        best = best.max(run);
    }
    best
}

/// A literal character, escaped when it could otherwise be read as a marker.
fn push_escaped(seg: &[Char], marks: &[Marks], i: usize, out: &mut String) {
    let c = seg[i].c;
    let prev = i.checked_sub(1).map(|k| seg[k].c);
    let next = seg.get(i + 1).map(|c| c.c);
    let edge = |k: Option<usize>| {
        // A marker is written next to this character.
        k.is_none_or(|k| k >= seg.len() || marks[k] != marks[i])
    };
    let quiet_neighbours = |f: fn(char) -> bool| {
        prev.is_some_and(f) && next.is_some_and(f) && !edge(i.checked_sub(1)) && !edge(Some(i + 1))
    };
    let escape = match c {
        '\\' | '`' | '[' | ']' => true,
        '*' | '~' => !quiet_neighbours(char::is_whitespace),
        '_' => !quiet_neighbours(char::is_whitespace) && !quiet_neighbours(char::is_alphanumeric),
        _ => false,
    };
    if escape {
        out.push('\\');
    }
    out.push(c);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Display text and per-char marks, for comparing results.
    fn shape(source: &str) -> (String, Vec<Marks>) {
        let r = read(source);
        (
            r.chars.iter().map(|c| c.c).collect(),
            r.chars.iter().map(|c| c.marks).collect(),
        )
    }

    /// Toggle `mark` on the shown text `pick` (first occurrence) in `source`.
    fn on(source: &str, pick: &str, mark: Mark) -> String {
        let inline = Inline::parse(source);
        let d = inline.display.find(pick).expect("pick is shown");
        let sel = inline.to_source_range(d..d + pick.len());
        toggle(source, sel, mark).expect("toggled").0
    }

    use Mark::*;

    #[test]
    fn bold_a_word_with_its_leading_space() {
        assert_eq!(
            on("this is test format", " test", Bold),
            "this is **test** format"
        );
        assert_eq!(
            on("this is test format", "test ", Bold),
            "this is **test** format"
        );
    }

    #[test]
    fn part_of_bold_unbolds_just_that_part() {
        let s = "this is **test** format";
        assert_eq!(on(s, "es", Bold), "this is **t**es**t** format");
        assert_eq!(on(s, "test", Bold), "this is test format");
        assert_eq!(on(s, "is test", Bold), "this **is test** format");
    }

    #[test]
    fn overlapping_and_union_merge_into_one_run() {
        let s = "this is **test** format";
        assert_eq!(on(s, "st form", Bold), "this is **test form**at");
        assert_eq!(
            on(s, "this is test format", Bold),
            "**this is test format**"
        );
        let s = "**ab** cd **ef**";
        assert_eq!(on(s, "ab cd ef", Bold), "**ab cd ef**");
    }

    #[test]
    fn different_marks_nest() {
        let s = "this is **test** format";
        assert_eq!(on(s, "is test", Italic), "this _is **test**_ format");
        assert_eq!(on(s, "es", Italic), "this is **t*es*t** format");
        assert_eq!(on(s, "test format", Strike), "this is ~~**test** format~~");
        let crossed = on(s, "st form", Italic);
        assert_eq!(shape(&crossed).0, "this is test format");
        assert_eq!(crossed, "this is **te*st*** *form*at");
    }

    #[test]
    fn code_is_innermost_and_literal() {
        assert_eq!(on("a *b c", "*b", Code), "a `*b` c");
        let s = on("**bold text**", "text", Code);
        assert_eq!(s, "**bold `text`**");
        assert_eq!(on(&s, "bold text", Code), "**`bold text`**");
        assert_eq!(on("**`x`**", "x", Code), "**x**");
    }

    #[test]
    fn links_keep_their_target_and_formatting_stays_inside_or_outside() {
        let s = "see [the docs](https://x.y/(1)) now";
        assert_eq!(
            on(s, "the", Bold),
            "see [**the** docs](https://x.y/(1)) now"
        );
        assert_eq!(
            on(s, "see the", Bold),
            "**see** [**the** docs](https://x.y/(1)) now"
        );
        assert_eq!(
            on("go https://x.y/a_b now", "x.y", Bold),
            "go [https://**x.y**/a_b](https://x.y/a_b) now"
        );
        assert_eq!(
            on("go https://x.y/a_b now", "go", Bold),
            "**go** https://x.y/a_b now"
        );
    }

    #[test]
    fn literal_markers_are_escaped_only_when_needed() {
        assert_eq!(on("2 * 3 = six", "six", Bold), "2 * 3 = **six**");
        assert_eq!(on("snake_case and x", "x", Bold), "snake_case and **x**");
        assert_eq!(on(r"a \*b\* c", "c", Bold), r"a \*b\* **c**");
        assert_eq!(on("**open and", "and", Italic), r"\*\*open _and_");
        assert_eq!(on("x ![i](a.png) y", "y", Bold), "x ![i](a.png) **y**");
    }

    #[test]
    fn intraword_italic_uses_stars() {
        assert_eq!(on("testing", "est", Italic), "t*est*ing");
        assert_eq!(on("testing", "est", Bold), "t**est**ing");
    }

    #[test]
    fn whitespace_only_or_empty_selection_changes_nothing_visible() {
        assert_eq!(toggle("a b", 1..1, Bold), None);
        let s = on("a b", " ", Bold);
        assert_eq!(shape(&s).0, "a b");
    }

    /// Every selection of every sample, for every mark, twice over (a second toggle on a
    /// shifted range): the shown text never changes, the range gets exactly the toggled
    /// state, and nothing outside it changes.
    #[test]
    fn exhaustive_toggles_keep_text_and_marks_exact() {
        let samples = [
            "this is test format",
            "this is **test** format",
            "a _b_ **c** ~~d~~ `e` f",
            "**bold _both_ bold** plain",
            "see [the **docs**](https://x.y/(1)) now",
            "go https://x.y/a_b now",
            "2 * 3 and snake_case",
            "testing words",
            r"esc \*x\* and ![i](a.png) end",
        ];
        let mut failures = Vec::new();
        for sample in samples {
            for mark in Mark::ALL {
                let (text, _) = shape(sample);
                let n = text.len();
                for a in 0..n {
                    for b in a + 1..=n {
                        if !text.is_char_boundary(a) || !text.is_char_boundary(b) {
                            continue;
                        }
                        check(sample, a..b, mark, &mut failures);
                        // A second, overlapping toggle on the result.
                        let inline = Inline::parse(sample);
                        let sel = inline.to_source_range(a..b);
                        if let Some((next, _)) = toggle(sample, sel, mark) {
                            let c = (a + 2).min(n);
                            let d = (b + 3).min(n);
                            if c < d {
                                for m2 in Mark::ALL {
                                    check(&next, c..d, m2, &mut failures);
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(
            failures.is_empty(),
            "{} failures, e.g.:\n{}",
            failures.len(),
            failures[..failures.len().min(15)].join("\n")
        );
    }

    /// The marks a toggle should leave.
    fn intended(
        rich: &Rich,
        chars: &[char],
        offsets: &[usize],
        range: &Range<usize>,
        mark: Mark,
    ) -> Vec<Marks> {
        let picked: Vec<usize> = (0..chars.len())
            .filter(|&k| range.contains(&offsets[k]) && !rich.chars[k].raw)
            .collect();
        let deciding: Vec<&usize> = picked
            .iter()
            .filter(|&&k| !(chars[k].is_whitespace() && mark != Mark::Code))
            .collect();
        let on = deciding.is_empty() || !deciding.iter().all(|&&k| mark.get(&rich.chars[k].marks));
        let mut want: Vec<Marks> = rich.chars.iter().map(|c| c.marks).collect();
        for k in picked {
            mark.set(&mut want[k], on);
        }
        want
    }

    /// Markdown can't write it: italic that needs `*` (a letter right outside it) touching
    /// bold, unless it sits cleanly inside the bold.
    fn intraword_cross(chars: &[char], want: &[Marks]) -> bool {
        let runs = |m: Mark| {
            let mut out = Vec::new();
            let mut k = 0;
            while k < want.len() {
                if m.get(&want[k]) {
                    let start = k;
                    while k < want.len() && m.get(&want[k]) {
                        k += 1;
                    }
                    out.push(start..k);
                } else {
                    k += 1;
                }
            }
            out
        };
        // An italic edge needs `*` (not `_`) when a letter is on its outer side.
        let star = |i: &Range<usize>| {
            (i.start > 0 && chars[i.start - 1].is_alphanumeric())
                || (i.end < chars.len() && chars[i.end].is_alphanumeric())
        };
        let (bold, italic) = (runs(Mark::Bold), runs(Mark::Italic));
        italic.iter().filter(|i| star(i)).any(|i| {
            bold.iter().any(|b| {
                let touches = b.start <= i.end && i.start <= b.end;
                let nested_inside = b.start < i.start && i.end < b.end;
                // `*` next to `**` fuses into one run that reads differently.
                touches && !(nested_inside && !star_edge_in_word(chars, i))
            })
        })
    }

    /// Both sides of an italic edge are letters.
    fn star_edge_in_word(chars: &[char], i: &Range<usize>) -> bool {
        let word = |e: usize| {
            e > 0 && e < chars.len() && chars[e - 1].is_alphanumeric() && chars[e].is_alphanumeric()
        };
        word(i.start) || word(i.end)
    }

    fn check(source: &str, range: Range<usize>, mark: Mark, failures: &mut Vec<String>) {
        let (text, _) = shape(source);
        let inline = Inline::parse(source);
        let sel = inline.to_source_range(range.clone());
        let picked = |k: usize| range.contains(&k);
        let offsets: Vec<usize> = text.char_indices().map(|(d, _)| d).collect();
        let chars: Vec<char> = text.chars().collect();
        let has_backtick = offsets
            .iter()
            .zip(&chars)
            .any(|(d, c)| picked(*d) && *c == '`');
        let rich = read(source);
        let Some((out, new_sel)) = toggle(source, sel, mark) else {
            // Refused: only allowed for code over a backtick, or bold and italic crossing
            // inside a word (Markdown has no way to write that).
            let want = intended(&rich, &chars, &offsets, &range, mark);
            if !(mark == Mark::Code && has_backtick) && !intraword_cross(&chars, &want) {
                failures.push(format!("refused {mark:?} {range:?} in {source:?}"));
            }
            return;
        };
        let (text2, after) = shape(&out);
        if text2 != text {
            failures.push(format!("text changed: {source:?} → {out:?}"));
            return;
        }
        let shown = &Inline::parse(&out).display;
        let back = Inline::parse(&out).to_display(new_sel.start)
            ..Inline::parse(&out).to_display(new_sel.end);
        if shown[back.clone()] != text[range.clone()] {
            failures.push(format!(
                "selection moved: {source:?} {range:?} → {out:?} {back:?}"
            ));
        }
        let on = turns_on(&rich, &range, mark);
        // Exact, or (where Markdown can't write it) grown to whole words.
        let exact = expect_marks(&rich, &chars, &offsets, &range, mark, on, &after);
        let wide = words(&rich, &range);
        if exact.is_err()
            && expect_marks(&rich, &chars, &offsets, &wide, mark, on, &after).is_ok()
            && intraword_cross(&chars, &intended(&rich, &chars, &offsets, &range, mark))
        {
            return;
        }
        if let Err(e) = exact {
            failures.push(format!("{mark:?} {range:?} in {source:?} → {out:?}: {e}"));
        }
    }

    /// `after` is `before` with `mark` set to `on` over `range` (spaces' emphasis aside).
    fn expect_marks(
        rich: &Rich,
        chars: &[char],
        offsets: &[usize],
        range: &Range<usize>,
        mark: Mark,
        on: bool,
        after: &[Marks],
    ) -> Result<(), String> {
        let before: Vec<Marks> = rich.chars.iter().map(|c| c.marks).collect();
        let picked = |k: usize| range.contains(&k);
        for k in 0..chars.len() {
            let ws = chars[k].is_whitespace();
            for m in Mark::ALL {
                if ws && m != Mark::Code {
                    continue;
                }
                let expect = if m == mark && picked(offsets[k]) && !rich.chars[k].raw {
                    on
                } else {
                    m.get(&before[k])
                };
                if m.get(&after[k]) != expect {
                    return Err(format!(
                        "char {k} {:?} {m:?} = {}",
                        chars[k],
                        m.get(&after[k])
                    ));
                }
            }
        }
        Ok(())
    }
}
