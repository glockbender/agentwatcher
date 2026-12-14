//! How many words a text has and how long its sentences are, for the `feature-article` skill.
//!
//! Code blocks and headings are not counted. A list item is read apart from its neighbours, so
//! it counts as a sentence of its own.
use std::fs;

const USAGE: &str = "Usage: scripts/devtool measure-sentences FILE.md";

/// The text without what is not prose: fenced code, and the lines that are headings.
fn prose(text: &str) -> String {
    // A line ends the same way however the file was saved.
    let text = text.replace("\r\n", "\n");
    let mut kept = String::new();
    let mut rest = text.as_str();
    // A fence that is never closed opens no block: what follows it is still text.
    while let Some((before, fenced)) = rest.split_once("```")
        && let Some((_, after)) = fenced.split_once("```")
    {
        kept.push_str(before);
        rest = after;
    }
    kept.push_str(rest);
    let lines: Vec<&str> = kept
        .split('\n')
        .map(|line| if line.starts_with('#') { "" } else { line })
        .collect();
    list_items_apart(&lines.join("\n"))
}

/// Ends the sentence before every list item: a line break, a `-` or a `*`, and space after it.
fn list_items_apart(text: &str) -> String {
    let mut apart = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('\n') {
        let after_break = rest[at + 1..].trim_start();
        let item = after_break
            .strip_prefix(['-', '*'])
            .filter(|item| item.starts_with(char::is_whitespace));
        if let Some(item) = item {
            apart.push_str(&rest[..at]);
            apart.push_str(". ");
            rest = item.trim_start();
        } else {
            apart.push_str(&rest[..=at]);
            rest = &rest[at + 1..];
        }
    }
    apart.push_str(rest);
    apart
}

/// The sentences of `prose`: it is cut at the space after a `.`, a `!` or a `?`, and a piece of
/// three characters or fewer is no sentence.
fn sentences(prose: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut start = 0;
    let mut after_a_stop = false;
    let mut characters = prose.char_indices().peekable();
    while let Some((at, character)) = characters.next() {
        if after_a_stop && character.is_whitespace() {
            found.push(&prose[start..at]);
            while characters
                .next_if(|(_, next)| next.is_whitespace())
                .is_some()
            {}
            start = characters.peek().map_or(prose.len(), |(next, _)| *next);
        }
        after_a_stop = matches!(character, '.' | '!' | '?');
    }
    found.push(&prose[start..]);
    found
        .into_iter()
        .map(str::trim)
        .filter(|sentence| sentence.chars().count() > 3)
        .collect()
}

fn word_count(text: &str) -> usize {
    text.split_whitespace().count()
}

/// What is printed about `text`, a line each.
fn report(text: &str) -> Vec<String> {
    let prose = prose(text);
    let mut sentences = sentences(&prose);
    let words: usize = sentences.iter().map(|one| word_count(one)).sum();
    let average = if sentences.is_empty() {
        0.0
    } else {
        words as f64 / sentences.len() as f64
    };
    let mut lines = vec![
        format!("слов: {}", word_count(&prose)),
        format!(
            "предложений: {}, средняя длина: {average:.1}",
            sentences.len()
        ),
    ];
    // The longest first; of two as long, the one that comes first in the text.
    sentences.sort_by_key(|one| std::cmp::Reverse(word_count(one)));
    for sentence in sentences.iter().take(3) {
        let on_one_line = sentence.split_whitespace().collect::<Vec<_>>().join(" ");
        let shown: String = on_one_line.chars().take(100).collect();
        lines.push(format!("  длинное ({}): {shown}", word_count(sentence)));
    }
    lines
}

pub fn run(arguments: &[String]) -> Result<(), String> {
    let [file] = arguments else {
        return Err(USAGE.into());
    };
    let text = fs::read_to_string(file).map_err(|error| format!("{file}: {error}"))?;
    for line in report(&text) {
        println!("{line}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_and_headings_are_not_prose() {
        let text = "# Заголовок статьи целиком\n\nПервое предложение текста. Второе!\n\n\
                    ```sh\nтут код. И ещё код.\n```\n\nПосле кода есть третье?\n";

        assert_eq!(
            sentences(&prose(text)),
            [
                "Первое предложение текста.",
                "Второе!",
                "После кода есть третье?"
            ]
        );
        assert_eq!(report(text)[0], "слов: 8");
        assert_eq!(report(text)[1], "предложений: 3, средняя длина: 2.7");
    }

    #[test]
    fn a_list_item_is_a_sentence_of_its_own() {
        let text = "Что делает программа\n- читает файл целиком\n* считает слова в нём\n\
                    и **не** пункт списка";

        assert_eq!(
            sentences(&prose(text)),
            [
                "Что делает программа.",
                "читает файл целиком.",
                "считает слова в нём\nи **не** пункт списка"
            ]
        );
    }

    #[test]
    fn a_file_saved_with_two_byte_line_ends_counts_the_same() {
        let text = "Что делает программа.\n- читает файл целиком\n- считает слова\n";

        assert_eq!(report(&text.replace('\n', "\r\n")), report(text));
    }

    #[test]
    fn a_fence_that_is_never_closed_hides_nothing() {
        assert_eq!(
            sentences(&prose("До забора. ```sh\nпосле забора всё ещё текст")),
            ["До забора.", "```sh\nпосле забора всё ещё текст"]
        );
    }

    #[test]
    fn the_three_longest_sentences_are_named_longest_first() {
        let text = "Раз два. Раз два три четыре. Раз. Раз   два\nтри. Раз два три четыре пять.";

        assert_eq!(
            report(text)[2..],
            [
                "  длинное (5): Раз два три четыре пять.",
                "  длинное (4): Раз два три четыре.",
                "  длинное (3): Раз два три.",
            ]
        );
    }

    #[test]
    fn a_long_sentence_is_shown_by_its_first_hundred_characters() {
        let text = "я ".repeat(80);

        let shown = report(&text)[2].clone();

        assert_eq!(
            shown.chars().count(),
            "  длинное (80): ".chars().count() + 100
        );
    }

    #[test]
    fn a_text_with_no_sentence_has_an_average_of_nothing() {
        assert_eq!(
            report("# Только заголовок\n"),
            ["слов: 0", "предложений: 0, средняя длина: 0.0"]
        );
    }
}
