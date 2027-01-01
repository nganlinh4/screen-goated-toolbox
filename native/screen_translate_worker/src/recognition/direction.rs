//! Turns a right-to-left line from picture order into reading order.

/// A stretch of letters or digits that runs from left to right, between `start` and `end`.
struct Word {
    start: usize,
    end: usize,
    has_letter: bool,
}

/// The reader returns a line as it stands in the picture, from the left. Arabic turns
/// around letter by letter. Numbers and foreign words inside it keep their own order.
pub(super) fn into_reading_order(line: &str) -> String {
    let characters: Vec<char> = line.chars().collect();
    let mut pieces: Vec<&[char]> = Vec::new();
    let mut at = 0;
    for run in left_to_right_runs(&characters) {
        pieces.extend(characters[at..run.start].chunks(1));
        pieces.push(&characters[run.start..run.end]);
        at = run.end;
    }
    pieces.extend(characters[at..].chunks(1));
    pieces.into_iter().rev().flatten().collect()
}

fn left_to_right_runs(characters: &[char]) -> Vec<Word> {
    let mut runs: Vec<Word> = Vec::new();
    for word in words(characters) {
        match runs.last_mut() {
            Some(run) if belongs_together(run, &characters[run.end..word.start], &word) => {
                run.end = word.end;
                run.has_letter |= word.has_letter;
            }
            _ => runs.push(word),
        }
    }
    runs
}

fn words(characters: &[char]) -> Vec<Word> {
    let mut words: Vec<Word> = Vec::new();
    for (at, character) in characters.iter().enumerate() {
        if !is_digit(*character) && !is_foreign_letter(*character) {
            continue;
        }
        let has_letter = !is_digit(*character);
        match words.last_mut() {
            Some(word) if word.end == at => {
                word.end += 1;
                word.has_letter |= has_letter;
            }
            _ => words.push(Word {
                start: at,
                end: at + 1,
                has_letter,
            }),
        }
    }
    words
}

/// Signs between foreign words stay with them. Between numbers only a single decimal,
/// thousands, time or date sign does: a dash or a space puts the next number to the left.
fn belongs_together(run: &Word, between: &[char], next: &Word) -> bool {
    if run.has_letter || next.has_letter {
        between.iter().all(|sign| {
            sign.is_ascii() && !sign.is_ascii_alphanumeric() && !"()[]{}<>\"".contains(*sign)
        })
    } else {
        matches!(between, ['.' | ',' | ':' | '/' | '٫' | '٬'])
    }
}

fn is_digit(character: char) -> bool {
    character.is_ascii_digit() || matches!(character, '٠'..='٩' | '۰'..='۹')
}

fn is_foreign_letter(character: char) -> bool {
    character.is_alphabetic() && !is_right_to_left(character)
}

pub(super) fn is_right_to_left(character: char) -> bool {
    matches!(character, '\u{0590}'..='\u{08FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFC}')
}

#[cfg(test)]
mod tests {
    use super::into_reading_order;

    #[test]
    fn letters_turn_around() {
        assert_eq!(into_reading_order("مالس"), "سلام");
    }

    #[test]
    fn every_kind_of_number_keeps_its_order() {
        for number in [
            "2026",
            "١٠",
            "۱۴۰۵",
            "3,500.75",
            "٤٫٨",
            "١٢٬٣٤٥",
            "09:30",
            "7/10/2026",
        ] {
            let picture = format!("{number} نم");
            assert_eq!(into_reading_order(&picture), format!("من {number}"));
        }
    }

    #[test]
    fn foreign_words_stay_whole() {
        assert_eq!(
            into_reading_order("ثدحأ وأ Android 14 عم"),
            "مع Android 14 أو أحدث"
        );
        assert_eq!(into_reading_order("Café-Bar يف"), "في Café-Bar");
    }

    #[test]
    fn signs_beside_numbers_turn_around_with_the_line() {
        assert_eq!(into_reading_order("%50 مصخ"), "خصم 50%");
        assert_eq!(into_reading_order("5566-021 :نفلت"), "تلفن: 021-5566");
        assert_eq!(into_reading_order("٣ ٢ ١"), "١ ٢ ٣");
    }
}
