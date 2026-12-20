use std::io::{self, BufRead, Write};

/// Включает UTF-8 в консоли Windows.
///
/// Без этого русский текст в выводе и вводе превращается в «кракозябры»,
/// поскольку консоль по умолчанию использует OEM-кодовую страницу.
pub fn init() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Console::{SetConsoleCP, SetConsoleOutputCP};
        const CP_UTF8: u32 = 65001;
        let _ = SetConsoleOutputCP(CP_UTF8);
        let _ = SetConsoleCP(CP_UTF8);
    }

    let _ = io::stdout().flush();
}

/// Читает строку из stdin. `None` означает конец ввода (EOF) или ошибку чтения.
pub fn read_line() -> Option<String> {
    let mut line = String::new();
    match io::stdin().lock().read_line(&mut line) {
        Ok(0) => None,
        Ok(_) => Some(strip_newline(&line)),
        Err(err) => {
            log::error!("ошибка чтения ввода: {err}");
            None
        }
    }
}

fn strip_newline(line: &str) -> String {
    line.trim_end_matches(['\r', '\n']).to_string()
}

/// Печатает строку и сразу сбрасывает буфер.
pub fn print_line(text: &str) {
    println!("{text}");
    let _ = io::stdout().flush();
}

/// Запрашивает число в диапазоне `min..=max`. Повторяет запрос при неверном вводе.
///
/// Возвращает `None` при EOF, чтобы меню не зацикливалось на закрытом stdin.
pub fn read_number_in_range(prompt: &str, min: usize, max: usize) -> Option<usize> {
    if min > max {
        log::error!("неверный диапазон для запроса числа: {min}..{max}");
        return None;
    }
    loop {
        print_line(prompt);
        let raw = read_line()?;
        let raw = raw.trim();
        match raw.parse::<usize>() {
            Ok(value) if (min..=max).contains(&value) => return Some(value),
            _ => print_line(&format!("введите число от {min} до {max}")),
        }
    }
}

/// Запрашивает произвольный текст. Пустая строка разрешена, если `allow_empty`.
pub fn read_text(prompt: &str, allow_empty: bool) -> Option<String> {
    loop {
        print_line(prompt);
        let raw = read_line()?;
        let value = raw.trim().to_string();
        if value.is_empty() && !allow_empty {
            print_line("значение не может быть пустым");
            continue;
        }
        return Some(value);
    }
}

/// Подтверждение действия: да/нет.
pub fn confirm(prompt: &str, default_yes: bool) -> Option<bool> {
    let hint = if default_yes { "[Д/н]" } else { "[д/Н]" };
    loop {
        print_line(&format!("{prompt} {hint} "));
        let Some(raw) = read_line() else {
            return Some(default_yes);
        };
        match raw.trim().to_ascii_lowercase().as_str() {
            "" => return Some(default_yes),
            "д" | "да" | "y" | "yes" => return Some(true),
            "н" | "нет" | "n" | "no" => return Some(false),
            _ => print_line("введите «д» (да) или «н» (нет)"),
        }
    }
}