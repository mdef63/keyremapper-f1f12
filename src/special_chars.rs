use anyhow::{Result, anyhow};

/// Специальный символ из каталога с описанием на русском языке.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpecialChar {
    pub value: &'static str,
    pub name: &'static str,
    pub code: &'static str,
}

/// Каталог символов: тире, валюты стран СНГ и прочие полезные знаки.
///
/// Для белорусского рубля (BYN) и молдавского лея (MDL) отдельных
/// кодовых позиций в Unicode нет, поэтому они здесь отсутствуют.
pub const CATALOG: &[SpecialChar] = &[
    // Тире и дефисы
    SpecialChar { value: "—", name: "Длинное тире (em dash)", code: "U+2014" },
    SpecialChar { value: "–", name: "Короткое тире (en dash)", code: "U+2013" },
    SpecialChar { value: "‐", name: "Дефис (hyphen)", code: "U+2010" },
    SpecialChar { value: "−", name: "Знак минус (minus sign)", code: "U+2212" },
    SpecialChar { value: "‑", name: "Неразрывный дефис", code: "U+2011" },
    SpecialChar { value: "―", name: "Горизонтальная линейка", code: "U+2015" },
    // Валюты
    SpecialChar { value: "₽", name: "Российский рубль", code: "U+20BD" },
    SpecialChar { value: "₴", name: "Украинская гривна", code: "U+20B4" },
    SpecialChar { value: "₸", name: "Казахский тенге", code: "U+20B8" },
    SpecialChar { value: "₾", name: "Грузинский лари", code: "U+20BE" },
    SpecialChar { value: "₼", name: "Азербайджанский манат", code: "U+20BC" },
    SpecialChar { value: "֏", name: "Армянский драм", code: "U+058F" },
    SpecialChar { value: "₮", name: "Монгольский тугрик", code: "U+20AE" },
    SpecialChar { value: "₺", name: "Турецкая лира", code: "U+20BA" },
    SpecialChar { value: "€", name: "Евро", code: "U+20AC" },
    SpecialChar { value: "$", name: "Доллар США", code: "U+0024" },
    SpecialChar { value: "£", name: "Фунт стерлингов", code: "U+00A3" },
    SpecialChar { value: "¥", name: "Иена / юань", code: "U+00A5" },
    SpecialChar { value: "₩", name: "Корейская вона", code: "U+20A9" },
    SpecialChar { value: "₹", name: "Индийская рупия", code: "U+20B9" },
    SpecialChar { value: "₪", name: "Израильский шекель", code: "U+20AA" },
    SpecialChar { value: "₣", name: "Франк", code: "U+20A3" },
    // Кавычки и пунктуация
    SpecialChar { value: "«", name: "Кавычка-ёлочка левая", code: "U+00AB" },
    SpecialChar { value: "»", name: "Кавычка-ёлочка правая", code: "U+00BB" },
    SpecialChar { value: "“", name: "Кавычка-лапки левая", code: "U+201C" },
    SpecialChar { value: "”", name: "Кавычка-лапки правая", code: "U+201D" },
    SpecialChar { value: "‚", name: "Одинарная кавычка нижняя", code: "U+201A" },
    SpecialChar { value: "‘", name: "Одинарная кавычка левая", code: "U+2018" },
    SpecialChar { value: "’", name: "Одинарная кавычка правая", code: "U+2019" },
    SpecialChar { value: "…", name: "Многоточие", code: "U+2026" },
    SpecialChar { value: "‰", name: "Промилле", code: "U+2030" },
    SpecialChar { value: "†", name: "Даггер (dagger)", code: "U+2020" },
    // Технические и математические знаки
    SpecialChar { value: "№", name: "Номер (numero)", code: "U+2116" },
    SpecialChar { value: "§", name: "Параграф", code: "U+00A7" },
    SpecialChar { value: "¶", name: "Знак абзаца (pilcrow)", code: "U+00B6" },
    SpecialChar { value: "©", name: "Копирайт", code: "U+00A9" },
    SpecialChar { value: "®", name: "Зарегистрированная марка", code: "U+00AE" },
    SpecialChar { value: "™", name: "Товарный знак", code: "U+2122" },
    SpecialChar { value: "°", name: "Градус", code: "U+00B0" },
    SpecialChar { value: "±", name: "Плюс-минус", code: "U+00B1" },
    SpecialChar { value: "×", name: "Знак умножения", code: "U+00D7" },
    SpecialChar { value: "÷", name: "Знак деления", code: "U+00F7" },
    SpecialChar { value: "≠", name: "Не равно", code: "U+2260" },
    SpecialChar { value: "≈", name: "Приблизительно равно", code: "U+2248" },
    SpecialChar { value: "≤", name: "Меньше или равно", code: "U+2264" },
    SpecialChar { value: "≥", name: "Больше или равно", code: "U+2265" },
    SpecialChar { value: "∞", name: "Бесконечность", code: "U+221E" },
    SpecialChar { value: "√", name: "Квадратный корень", code: "U+221A" },
    SpecialChar { value: "∑", name: "Знак суммы", code: "U+2211" },
    SpecialChar { value: "π", name: "Пи", code: "U+03C0" },
    // Маркеры и стрелки
    SpecialChar { value: "•", name: "Маркер списка (bullet)", code: "U+2022" },
    SpecialChar { value: "✓", name: "Галочка", code: "U+2713" },
    SpecialChar { value: "✔", name: "Жирная галочка", code: "U+2714" },
    SpecialChar { value: "✕", name: "Крестик", code: "U+2715" },
    SpecialChar { value: "☑", name: "Галочка в квадрате", code: "U+2611" },
    SpecialChar { value: "→", name: "Стрелка вправо", code: "U+2192" },
    SpecialChar { value: "←", name: "Стрелка влево", code: "U+2190" },
    SpecialChar { value: "↑", name: "Стрелка вверх", code: "U+2191" },
    SpecialChar { value: "↓", name: "Стрелка вниз", code: "U+2193" },
    SpecialChar { value: "⇒", name: "Двойная стрелка вправо", code: "U+21D2" },
    SpecialChar { value: "↔", name: "Двухнаправленная стрелка", code: "U+2194" },
    // Пробелы
    SpecialChar { value: "\u{00A0}", name: "Неразрывный пробел", code: "U+00A0" },
];

/// Разбор пользовательского ввода символа: `0x20BD`, `U+20BD`, `\u20BD`,
/// десятичный код, шестнадцатеричный код без префикса или сам символ.
///
/// Чистый десятичный код (только цифры) трактуется как десятичный, поэтому
/// для шестнадцатеричных кодов, состоящих из одних цифр, нужен префикс
/// `0x` или `U+`.
pub fn parse_char_input(input: &str) -> Result<char> {
    let text = input.trim();
    if text.is_empty() {
        return Err(anyhow!("пустой ввод"));
    }

    let (digits, decimal) = if let Some(rest) = strip_prefix_case(text, "0x") {
        (rest, false)
    } else if let Some(rest) = strip_prefix_case(text, "u+") {
        (rest, false)
    } else if let Some(rest) = strip_prefix_case(text, "u-") {
        (rest, false)
    } else if let Some(rest) = text.strip_prefix("\\u") {
        if rest.chars().count() != 4 {
            return Err(anyhow!("\\u требует ровно 4 шестнадцатеричные цифры"));
        }
        (rest, false)
    } else if let Some(rest) = text.strip_prefix("\\U") {
        if rest.chars().count() != 8 {
            return Err(anyhow!("\\U требует ровно 8 шестнадцатеричных цифр"));
        }
        (rest, false)
    } else if is_all_ascii_digits(text) {
        (text, true)
    } else if let Some(character) = single_char(text) {
        return Ok(character);
    } else if is_all_hex_digits(text) {
        (text, false)
    } else {
        return Err(anyhow!(
            "не удалось разобрать {input:?}: используйте 0x20BD, U+20BD, \\u20BD, десятичный код или один символ"
        ));
    };

    if digits.is_empty() {
        return Err(anyhow!("не указан код символа"));
    }

    let radix = if decimal { 10 } else { 16 };
    let code = u32::from_str_radix(digits, radix)
        .map_err(|_| anyhow!("некорректный код символа: {input:?}"))?;

    code_to_char(code)
        .ok_or_else(|| anyhow!("код U+{code:04X} не является допустимым символом Unicode"))
}

fn code_to_char(code: u32) -> Option<char> {
    let ch = char::from_u32(code)?;
    // Служебные символы не имеют смысла для вставки в текст.
    if ch.is_control() || ch == '\u{FFFD}' {
        return None;
    }
    Some(ch)
}

/// Срезает ASCII-префикс. Возвращает `None`, если префикса нет или строка
/// короче: `str::get` не паникует на границе символа, в отличие от срезов.
fn strip_prefix_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) {
        Some(&text[prefix.len()..])
    } else {
        None
    }
}

/// Символ, если строка состоит ровно из одного символа.
fn single_char(text: &str) -> Option<char> {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(character), None) => Some(character),
        _ => None,
    }
}

fn is_all_ascii_digits(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_digit())
}

fn is_all_hex_digits(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_prefixed_hex() {
        assert_eq!(parse_char_input("0x20BD").unwrap(), '₽');
        assert_eq!(parse_char_input("0X20BD").unwrap(), '₽');
        assert_eq!(parse_char_input("U+20BD").unwrap(), '₽');
        assert_eq!(parse_char_input("u+20bd").unwrap(), '₽');
        assert_eq!(parse_char_input("0x20bd").unwrap(), '₽');
    }

    #[test]
    fn parses_escapes() {
        assert_eq!(parse_char_input("\\u20BD").unwrap(), '₽');
        assert_eq!(parse_char_input("\\U000020BD").unwrap(), '₽');
        assert!(parse_char_input("\\u20B").is_err());
        assert!(parse_char_input("\\u20BBD").is_err());
    }

    #[test]
    fn parses_decimal_and_bare_hex() {
        assert_eq!(parse_char_input("63").unwrap(), '?');
        assert_eq!(parse_char_input("8364").unwrap(), '€');
        assert_eq!(parse_char_input("20BD").unwrap(), '₽');
        // Чистые цифры трактуются как десятичный код, а не как шестнадцатеричный.
        assert_eq!(parse_char_input("0x2014").unwrap(), '—');
        assert_ne!(parse_char_input("2014").unwrap(), '—');
    }

    #[test]
    fn passes_single_character_through() {
        assert_eq!(parse_char_input("₽").unwrap(), '₽');
        assert_eq!(parse_char_input("—").unwrap(), '—');
        assert_eq!(parse_char_input("  €  ").unwrap(), '€');
    }

    #[test]
    fn rejects_invalid_input() {
        assert!(parse_char_input("").is_err());
        assert!(parse_char_input("   ").is_err());
        assert!(parse_char_input("0x").is_err());
        assert!(parse_char_input("0x110000").is_err());
        assert!(parse_char_input("0xD800").is_err(), "суррогат должен отклоняться");
        assert!(parse_char_input("0x0000").is_err(), "Null-символ должен отклоняться");
        assert!(parse_char_input("привет").is_err());
        assert!(parse_char_input("—–").is_err());
    }

    #[test]
    fn catalog_entries_are_consistent() {
        for entry in CATALOG {
            assert!(
                !entry.value.is_empty(),
                "пустое значение у {}",
                entry.name
            );
            assert!(
                !entry.name.is_empty(),
                "пустое описание у {:?}",
                entry.value
            );
            let parsed = parse_char_input(entry.code).expect("код каталога должен разбираться");
            assert_eq!(parsed, entry.value.chars().next().expect("символ"), "{}", entry.code);
        }
    }

    #[test]
    fn catalog_contains_required_cis_currencies() {
        for required in ["₽", "₴", "₸", "₾", "₼", "֏", "₮"] {
            assert!(
                CATALOG.iter().any(|e| e.value == required),
                "в каталоге нет символа {required}"
            );
        }
    }

    #[test]
    fn catalog_contains_required_dashes() {
        for required in ["—", "–", "‐", "−"] {
            assert!(
                CATALOG.iter().any(|e| e.value == required),
                "в каталоге нет тире {required}"
            );
        }
    }

    #[test]
    fn catalog_has_no_duplicate_values() {
        let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
        for entry in CATALOG {
            assert!(
                seen.insert(entry.value),
                "дублирующийся символ {}: {}",
                entry.value,
                entry.name
            );
        }
    }
}