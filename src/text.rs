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
}
