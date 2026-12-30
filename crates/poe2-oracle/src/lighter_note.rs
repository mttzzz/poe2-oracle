//! What the panel says over listings a lighter search found: that the trade site takes only simple
//! searches now, and what this one left out for it (`trade_client::complexity`) -- which other
//! listings may be among them, and which checked rows they weren't asked for. Pure, so its test
//! runs everywhere; `ui::panel::results` draws it beside the button that signs in.

use trade_client::complexity::LeftOut;

use crate::tr;

/// How many rows left out are named; the rest are counted.
const ROWS_NAMED: usize = 2;
/// How much of a row's text is named, in characters: some modifiers fill two lines.
const ROW_LENGTH: usize = 44;

/// The note, for a player who is `signed_in` or not; `row_text` is a row's text by its place. `None`
/// when the search left nothing out that could change the price.
pub fn text(
    left_out: &[LeftOut],
    signed_in: bool,
    row_text: impl Fn(usize) -> Option<String>,
) -> Option<String> {
    if left_out.is_empty() {
        return None;
    }
    let mut note = if signed_in {
        tr!("The trade site takes only simpler searches now.")
    } else {
        tr!("Without signing in, the trade site takes only simple searches now.")
    }
    .to_owned();
    let mut kinds = Vec::new();
    let mut rows = Vec::new();
    for part in left_out {
        match *part {
            LeftOut::Corrupted(false) => kinds.push(tr!("corrupted items")),
            LeftOut::Corrupted(true) => kinds.push(tr!("uncorrupted items")),
            LeftOut::Fractured(false) => kinds.push(tr!("fractured items")),
            LeftOut::Fractured(true) => kinds.push(tr!("unfractured items")),
            LeftOut::Mutated(false) => kinds.push(tr!("cultivated uniques")),
            LeftOut::Mutated(true) => kinds.push(tr!("uncultivated uniques")),
            LeftOut::Row(row) => rows.extend(row_text(row)),
        }
    }
    // An item is a unique or can be fractured, never both: two kinds at most.
    let kinds = match kinds[..] {
        [] => None,
        [one] => Some(one.to_owned()),
        [one, other, ..] => Some(tr!("{one} and {other}", one = one, other = other)),
    };
    if let Some(kinds) = kinds {
        note.push(' ');
        note.push_str(&tr!(
            "It was made simpler: {kinds} may be among the listings.",
            kinds = kinds
        ));
    }
    if !rows.is_empty() {
        let named = rows.iter().take(ROWS_NAMED);
        let named: Vec<String> = named
            .map(|row| tr!("“{row}”", row = shortened(row)))
            .collect();
        let named = named.join(", ");
        let more = rows.len().saturating_sub(ROWS_NAMED);
        note.push(' ');
        note.push_str(&if more == 0 {
            tr!("Left out of the search: {rows}.", rows = named)
        } else {
            tr!(
                "Left out of the search: {rows} and {more} more.",
                rows = named,
                more = more
            )
        });
    }
    Some(note)
}

/// `row` on one line: the words of it that fit in `ROW_LENGTH` characters.
fn shortened(row: &str) -> String {
    let mut line = String::new();
    let mut length = 0;
    for word in row.split_whitespace() {
        length += word.chars().count() + 1;
        if length > ROW_LENGTH && !line.is_empty() {
            line.push('…');
            break;
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Lang, with_lang};

    /// The note in both languages, over rows named as given.
    fn said(left_out: &[LeftOut], signed_in: bool, rows: &[&str]) -> (String, String) {
        let note = || {
            text(left_out, signed_in, |row| {
                rows.get(row).map(|&row| row.to_owned())
            })
            .unwrap_or_default()
        };
        (
            with_lang(Lang::Russian, note),
            with_lang(Lang::English, note),
        )
    }

    #[test]
    fn the_note_says_what_may_be_among_the_listings() {
        let (russian, english) = said(&[LeftOut::Corrupted(false)], false, &[]);
        assert_eq!(
            russian,
            "Без входа сайт сейчас принимает только простые запросы. Искали проще: среди лотов \
             могут быть осквернённые."
        );
        assert_eq!(
            english,
            "Without signing in, the trade site takes only simple searches now. It was made \
             simpler: corrupted items may be among the listings."
        );
        let both = [LeftOut::Corrupted(true), LeftOut::Fractured(false)];
        assert_eq!(
            said(&both, true, &[]).0,
            "Сайт сейчас принимает только запросы попроще. Искали проще: среди лотов могут быть \
             неосквернённые и расколотые."
        );
        assert_eq!(said(&[], false, &[]).0, "");
    }

    #[test]
    fn the_note_names_the_first_rows_left_out_and_counts_the_rest() {
        let rows = [
            "Гнёзда: 1",
            "101% усиление эффекта пассивных умений гнёзд для самоцветов\nсо вставленными \
             осквернёнными волшебными самоцветами",
            "146 к максимуму маны",
            "2 к уровню всех камней чар",
        ];
        let left_out = [1, 0, 2, 3].map(LeftOut::Row);
        assert_eq!(
            said(&left_out[..2], false, &rows).0,
            "Без входа сайт сейчас принимает только простые запросы. Не вошли в поиск: «101% \
             усиление эффекта пассивных умений…», «Гнёзда: 1»."
        );
        let (russian, english) = said(&left_out, false, &rows);
        assert!(russian.ends_with("«Гнёзда: 1» и ещё 2."), "{russian}");
        assert!(english.ends_with("“Гнёзда: 1” and 2 more."), "{english}");
    }
}
