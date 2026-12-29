//! The one component that draws a request's command. Whole and never cut: long lines wrap, each line keeps its number,
//! and the text is forced left to right. The core already made every hidden character visible. Colours come from the
//! helper's one highlighter as spans; they change how the text looks, never the text. It reports when the person has
//! seen the end.

use leptos::{html, prelude::*};
use steward_wire::{Kind, Paint};

use crate::labels;

/// One run of text with one look.
struct Run {
    text: String,
    kind: Option<Kind>,
}

/// The command as lines of runs. Spans count UTF-16 units; one outside the text is left out.
fn lines_of(body: &str, colors: &[Paint]) -> Vec<Vec<Run>> {
    let units: usize = body.encode_utf16().count();
    let mut look: Vec<Option<Kind>> = vec![None; units];
    for Paint(start, len, kind) in colors {
        if *len == 0 || start.checked_add(*len).is_none_or(|end| end > units) {
            continue;
        }
        for slot in &mut look[*start..start + len] {
            *slot = Some(*kind);
        }
    }
    let mut lines = vec![vec![]];
    let mut at = 0;
    for c in body.chars() {
        let kind = look.get(at).copied().flatten();
        at += c.len_utf16();
        if c == '\n' {
            lines.push(vec![]);
            continue;
        }
        let Some(line) = lines.last_mut() else {
            continue;
        };
        match line.last_mut() {
            Some(Run { text, kind: k }) if *k == kind => text.push(c),
            _ => line.push(Run {
                text: c.to_string(),
                kind,
            }),
        }
    }
    lines
}

fn class_of(kind: Option<Kind>) -> &'static str {
    match kind {
        None => "",
        Some(Kind::Program) => "paint--program",
        Some(Kind::Flag) => "paint--flag",
        Some(Kind::Text) => "paint--text",
        Some(Kind::Variable) => "paint--variable",
        Some(Kind::Operator) => "paint--operator",
        Some(Kind::Comment) => "paint--comment",
        Some(Kind::Secret) => "paint--secret",
    }
}

#[component]
pub fn SheetView(
    body: String,
    detail: String,
    colors: Vec<Paint>,
    on_read_to_end: Callback<()>,
) -> impl IntoView {
    let scroller = NodeRef::<html::Div>::new();
    let at_end = move || {
        scroller
            .get()
            .is_some_and(|el| el.scroll_top() + el.client_height() + 2 >= el.scroll_height())
    };
    // A command that fits is read once it is drawn.
    Effect::new(move |_| {
        if at_end() {
            on_read_to_end.run(());
        }
    });
    let lines = lines_of(&body, &colors);
    // Set through the DOM, not a style attribute: the page's policy allows no inline style.
    let digits = format!("{}ch", lines.len().to_string().len().max(2));
    view! {
        <figure class="sheet-view">
            <figcaption class="sheet-view__detail">{detail}</figcaption>
            <div class="sheet-view__body" dir="ltr" tabindex="0" node_ref=scroller
                on:scroll=move |_| if at_end() { on_read_to_end.run(()) }>
                <ol class="sheet-view__lines" style:--digits=digits>
                    {lines.into_iter().map(|runs| view! {
                        <li class="sheet-view__line"><code>
                            {runs.into_iter().map(|r| view! { <span class=class_of(r.kind)>{r.text}</span> }).collect_view()}
                        </code></li>
                    }).collect_view()}
                </ol>
            </div>
        </figure>
    }
}

/// The hint under a command that is not read yet.
#[component]
pub fn ReadFirst() -> impl IntoView {
    view! { <p class="sheet-view__hint">{labels::READ_FIRST}</p> }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(lines: &[Vec<Run>]) -> Vec<String> {
        lines
            .iter()
            .map(|l| l.iter().map(|r| r.text.as_str()).collect())
            .collect()
    }

    #[test]
    fn every_character_stays_and_lines_split_at_newlines() {
        let body = "a\u{202e}b\n\nc";
        let lines = lines_of(body, &[]);
        assert_eq!(text(&lines), ["a\u{202e}b", "", "c"]);
    }

    #[test]
    fn spans_count_utf16_and_one_outside_the_text_is_left_out() {
        // "😀" is two UTF-16 units: the flag starts after it.
        let body = "😀 -x";
        let lines = lines_of(body, &[Paint(3, 2, Kind::Flag), Paint(4, 9, Kind::Secret)]);
        let runs: Vec<(&str, Option<Kind>)> =
            lines[0].iter().map(|r| (r.text.as_str(), r.kind)).collect();
        assert_eq!(runs, [("😀 ", None), ("-x", Some(Kind::Flag))]);
    }
}
