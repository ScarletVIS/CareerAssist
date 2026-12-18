// Shared by local chat lookup and draft review. Keep numbers as whole words:
// "Grill1" can match "гриль 1", but never "гриль 12".
pub(super) fn name_words(value: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut numeric = false;
    for ch in value.chars().flat_map(char::to_lowercase) {
        let part = ch.is_alphanumeric() || (!word.is_empty() && matches!(ch, '+' | '#'));
        if !word.is_empty() && (!part || numeric != ch.is_numeric()) {
            words.push(std::mem::take(&mut word));
        }
        if part {
            numeric = ch.is_numeric();
            word.push(if ch == 'ё' { 'е' } else { ch });
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

pub(super) fn same_name(a: &str, b: &str) -> bool {
    let left = name_words(a);
    !left.is_empty() && same_words(&left, &name_words(b))
}

pub(super) fn same_words(a: &[String], b: &[String]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            if a == b {
                return true;
            }
            // Only transliterate across alphabets. Don't collapse distinct Latin
            // spellings, guess abbreviations, or use edit distance on short names.
            let (latin, russian) = if a.is_ascii() { (a, b) } else { (b, a) };
            latin.len() >= 3
                && latin.bytes().all(|c| c.is_ascii_alphabetic())
                && russian.chars().all(|c| ('а'..='я').contains(&c))
                && folded(latin) == folded(russian)
        })
}

fn folded(word: &str) -> String {
    let mut result = String::new();
    for ch in word.chars() {
        let sound = match ch {
            'а' => "a",
            'б' => "b",
            'в' => "v",
            'г' => "g",
            'д' => "d",
            'е' | 'э' => "e",
            'ж' => "zh",
            'з' => "z",
            'и' => "i",
            'й' | 'ы' => "y",
            'к' => "k",
            'л' => "l",
            'м' => "m",
            'н' => "n",
            'о' => "o",
            'п' => "p",
            'р' => "r",
            'с' => "s",
            'т' => "t",
            'у' => "u",
            'ф' => "f",
            'х' => "kh",
            'ц' => "ts",
            'ч' => "ch",
            'ш' => "sh",
            'щ' => "shch",
            'ю' => "yu",
            'я' => "ya",
            'ь' | 'ъ' => "",
            _ => {
                result.push(ch);
                continue;
            }
        };
        result.push_str(sound);
    }
    // Russian transcriptions often lose doubled consonants (Grill → гриль).
    let mut previous = None;
    result.retain(|ch| previous.replace(ch) != Some(ch) || "aeiouy".contains(ch));
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transliteration_preserves_numbers_and_does_not_fuzz_same_script_names() {
        for (a, b) in [
            ("«гриль 1»", "Grill1"),
            ("Грилл-1", "GRILL 1"),
            ("Спутник", "Sputnik"),
        ] {
            assert!(same_name(a, b));
            assert!(same_name(b, a));
        }
        for (a, b) in [
            ("Гриль 1", "Grill 10"),
            ("Gril", "Grill"),
            ("гриль", "грил"),
            ("ИТ", "IT"),
            ("C++", "C#"),
            ("гриль", "Grill 1"),
        ] {
            assert!(!same_name(a, b));
        }
    }
}
