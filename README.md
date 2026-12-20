# KeyRemapper

Программа для переназначения клавиш F1–F12: вставка текста, специальных символов и даты/времени.

## Возможности

- **Глобальный перехват** F1–F12 с подавлением нажатия (активное окно не получает клавишу)
- **Три типа действий:** текст, спецсимвол из каталога, дата/время по формату
- **Фильтр по процессам:** перехват только в выбранных приложениях или глобально
- **GUI-редактор** для настройки клавиш и параметров
- **Профили конфигурации:** несколько наборов назначений
- **Автозапуск** вместе с Windows
- **Защита от двойного запуска** через именованный мьютекс
- **Переключатель** Ctrl+Shift+F12 для включения/выключения перехвата

## Сборка

Требуется Rust 1.74+ и toolchain `x86_64-pc-windows-gnu` (MinGW-w64).

```bash
# С GUI (рекомендуется)
cargo build --release --features gui

# Без GUI (только консоль)
cargo build --release
```

Исполняемый файл: `target/release/keyremapper.exe`

## Использование

### GUI-редактор (по умолчанию при двойном клике)

Запустите `keyremapper.exe` без аргументов — откроется окно настройки.

### Командная строка

```bash
# Запуск перехвата
keyremapper.exe run

# Запуск с профилем
keyremapper.exe run --profile work

# Тихий режим (без вывода в консоль)
keyremapper.exe run --minimized

# Настройка через консоль
keyremapper.exe configure

# Список процессов для добавления в фильтр
keyremapper.exe list-processes

# Управление автозапуском
keyremapper.exe autostart --enable
keyremapper.exe autostart --disable

# Список профилей
keyremapper.exe profiles
```

## Конфигурация

Файл `config.json` создаётся автоматически рядом с исполняемым файлом (или в `%APPDATA%\KeyRemapper\`).

Пример:

```json
{
  "version": 1,
  "settings": {
    "log_level": "info",
    "reload_config_on_change": false,
    "exclude_own_process": true,
    "typing_delay_ms": 0
  },
  "target_processes": [
    { "name": "browser.exe" }
  ],
  "remappings": {
    "F1": { "type": "text", "value": "Здравствуйте!" },
    "F5": { "type": "special_char", "value": "—" },
    "F10": { "type": "datetime", "format": "%d.%m.%Y" }
  }
}
```

## Горячие клавиши

- **Ctrl+Shift+F12** — включить/выключить перехват во время работы программы

## Лицензия

MIT