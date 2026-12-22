# CollectionViewer

Файловий менеджер із колекціями, тегами, мініатюрами, пошуком за зразком, дублікатами
й людьми на фото. Rust + GTK4, Linux x64 (Ubuntu 26.04 і LMDE 7).

## Встановлення

`cargo xtask dist` складає готову програму в `dist/CollectionViewer`. Теку можна перенести куди
завгодно; `./install.sh` у ній додає програму в меню, а `./install.sh --remove` прибирає її звідти.

У системі потрібні GTK 4.18 або новіший і libarchive (`libgtk-4-1`, `libarchive13t64`), а для
мініатюр відео — `ffmpeg`. Решта лежить у самій теці.

Налаштування — у `~/.config/CollectionViewer/settings.json`, журнал — поруч, у
`CollectionViewer.log`.

## Збирання й запуск

Потрібен Rust із `rust-toolchain.toml` (ставиться через rustup), системні бібліотеки
розробки GTK4 і libarchive, а для кадрів відео — `ffmpeg`. Нативні бібліотеки, які йдуть разом
із програмою, кладе в `lib/` перша команда; їхні версії й контрольні суми записані в
`crates/xtask/src/libs.rs`.

```
cargo xtask libs             # один раз після клонування
cargo run -p cv-app          # програма
cargo run -p cv-tools -- …   # те саме ядро без інтерфейсу
cargo test --workspace       # тести
cargo xtask ci               # повна перевірка перед комітом
cargo xtask dist             # готова програма в dist/CollectionViewer
```

## Структура

| Тека | Що це |
| --- | --- |
| `crates/cv-core` | Шляхи, назви, блок тегів, сортування, текстові правила, налаштування, журнал, поступ |
| `crates/cv-media` | libvips, мініатюри, p\_hash, кадр відео, ONNX Runtime, обличчя |
| `crates/cv-collection` | База колекції, узгодженість із диском, пошук, дублікати, люди |
| `crates/cv-fileops` | Файлові операції з історією скасування |
| `crates/cv-desktop` | Сервіси системи без GTK: кошик, типова програма, тип вмісту, диски |
| `crates/cv-app` | Вікна на GTK4 |
| `crates/cv-tools` | Командний рядок: перевірка колекції, заміри |
| `crates/xtask` | Автоматизація: повна перевірка, пакування |

Залежності йдуть лише знизу вгору; GTK є тільки в `cv-app`.
