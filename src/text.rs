//! Turns Brazilian Portuguese product names into search keys.

/// Lowercases, removes accents and punctuation, and keeps the decimal point of numbers.
pub fn fold(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    for (i, &c) in chars.iter().enumerate() {
        let c = plain(c);
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if (c == '.' || c == ',')
            && is_digit(i.checked_sub(1).and_then(|p| chars.get(p)))
            && is_digit(chars.get(i + 1))
        {
            out.push('.');
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out
}

fn is_digit(c: Option<&char>) -> bool {
    c.is_some_and(char::is_ascii_digit)
}

fn plain(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ã' | 'ä' | 'Á' | 'À' | 'Â' | 'Ã' | 'Ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' | 'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => 'u',
        'ç' | 'Ç' => 'c',
        'ñ' | 'Ñ' => 'n',
        _ => c,
    }
}

/// Gives words that sound the same one key: "xampu" and "champu", "melita" and "melitta", "pães" and "pão".
pub fn key(word: &str) -> String {
    let mut t = singular(word);
    for (from, to) in SOUNDS {
        if t.contains(from) {
            t = t.replace(from, to);
        }
    }
    let t = t.strip_prefix('h').unwrap_or(&t);
    let mut out = String::with_capacity(t.len());
    for c in t.chars() {
        if c.is_ascii_digit() || !out.ends_with(c) {
            out.push(c);
        }
    }
    out
}

/// The order matters: "ch" has to change before "c".
const SOUNDS: [(&str, &str); 16] = [
    ("ph", "f"),
    ("sh", "x"),
    ("ch", "x"),
    ("th", "t"),
    ("y", "i"),
    ("que", "ke"),
    ("qui", "ki"),
    ("q", "k"),
    ("ce", "se"),
    ("ci", "si"),
    ("c", "k"),
    ("z", "s"),
    ("ou", "o"),
    ("ei", "e"),
    ("np", "mp"),
    ("nb", "mb"),
];

fn singular(word: &str) -> String {
    let cut = |n: usize, end: &str| format!("{}{end}", &word[..word.len() - n]);
    let ends = |list: &[&str]| list.iter().any(|end| word.ends_with(end));
    if !word.is_ascii() || word.len() <= 3 {
        word.to_string()
    } else if ends(&["oes", "aes"]) {
        cut(3, "ao")
    } else if ends(&["ais", "eis", "ois"]) {
        cut(2, "l")
    } else if ends(&["ns"]) {
        cut(2, "m")
    } else if word.len() > 4 && ends(&["res", "zes"]) {
        cut(2, "")
    } else if ends(&["s"]) && !ends(&["ss"]) {
        cut(1, "")
    } else {
        word.to_string()
    }
}

/// The keys of a text. Sizes get one form, so "1 litro", "1l" and "1000ml" are equal.
pub fn words(text: &str) -> Vec<String> {
    let folded = fold(text);
    let mut parts = folded.split_ascii_whitespace().peekable();
    let mut out = Vec::new();
    while let Some(part) = parts.next() {
        let digits = part.len()
            - part
                .trim_start_matches(|c: char| c.is_ascii_digit() || c == '.')
                .len();
        let (number, mut unit) = part.split_at(digits);
        if unit.is_empty()
            && let Some(next) = parts.next_if(|next| unit_factor(next).is_some())
        {
            unit = next;
        }
        if !number.is_empty()
            && let Some((factor, symbol)) = unit_factor(unit)
            && let Ok(amount) = number.parse::<f64>()
        {
            out.push(format!(
                "={}{symbol}",
                (amount * factor * 1000.0).round() / 1000.0
            ));
        } else if unit.is_empty() {
            out.push(number.to_string());
        } else if !STOP.contains(&part) {
            out.push(key(full_word(part)));
        }
    }
    out.retain(|word| !word.is_empty());
    out
}

const STOP: [&str; 22] = [
    "a", "o", "as", "os", "e", "de", "da", "do", "das", "dos", "em", "no", "na", "nos", "nas",
    "ao", "para", "pra", "p", "c", "por", "aprox",
];

/// Short forms in the names of Nicolini and Peruzzo that are not the start of the full word.
fn full_word(short: &str) -> &str {
    match short {
        "hig" => "higienico",
        "bco" => "branco",
        "bca" => "branca",
        "sta" => "santa",
        "sto" => "santo",
        "rfgte" | "refrig" => "refrigerante",
        "bov" => "bovina",
        "fgo" => "frango",
        "choc" => "chocolate",
        _ => short,
    }
}

fn unit_factor(unit: &str) -> Option<(f64, &'static str)> {
    match unit {
        "kg" | "kilo" | "kilos" | "quilo" | "quilos" => Some((1000.0, "g")),
        "g" | "gr" | "grs" | "grama" | "gramas" => Some((1.0, "g")),
        "l" | "lt" | "lts" | "litro" | "litros" => Some((1000.0, "ml")),
        "ml" => Some((1.0, "ml")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_accents_and_keeps_decimals() {
        assert_eq!(
            fold("Pão De Açúcar, 2,5 Litros (Ç)"),
            "pao de acucar 2.5 litros c "
        );
        assert_eq!(fold("C/30 1.5L"), "c 30 1.5l");
    }

    #[test]
    fn gives_similar_words_one_key() {
        for (a, b) in [
            ("xampu", "champu"),
            ("melita", "melitta"),
            ("paes", "pao"),
            ("igienico", "higienico"),
            ("musarela", "mussarela"),
            ("tomates", "tomate"),
            ("ceda", "seda"),
            ("jornais", "jornal"),
            ("quejo", "queijo"),
            ("bombons", "bombom"),
            ("flores", "flor"),
        ] {
            assert_eq!(key(a), key(b), "{a} and {b}");
        }
        assert_ne!(key("carne"), key("carvao"));
    }

    #[test]
    fn gives_equal_sizes_one_form() {
        for text in [
            "leite 1 litro",
            "Leite 1L",
            "leite 1000ml",
            "leite de 1,0 lt",
        ] {
            assert_eq!(words(text), ["lete", "=1000ml"], "{text}");
        }
        assert_eq!(words("arroz 5 quilos"), words("Arroz 5kg"));
        assert_eq!(words("leite 1l + 2 ovos"), ["lete", "=1000ml", "2", "ovo"]);
    }

    #[test]
    fn reads_short_forms_of_store_names() {
        assert_eq!(words("PAPEL HIG"), words("papel higiênico"));
        assert_eq!(words("LEITE STA CLARA"), words("Leite Santa Clara"));
    }
}
