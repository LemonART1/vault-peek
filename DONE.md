# Vault Peek

Проверки выполнены на Windows 10 Pro, сборка 19045, Ryzen 5 5600. Rust и Cargo 1.100.1. Edge 159.0.4402.55.

## Этапы

| Этап | Результат |
| --- | --- |
| 1. Подключение черновых модулей | Cargo fmt, Clippy и 7 тестов прошли. Исправлена сборка модуля шрифтов и структура синтетического TTF. |
| 2. Ядро и форматы | Cargo fmt, Clippy и 11 тестов прошли. Добавлены геометрия, WAV, кэш миниатюр, тесты форматов и сравнение содержимого папки до и после чтения. |
| 3. Скорость | Cargo fmt, Clippy и 11 обычных тестов прошли. Запущен отдельный релизный тест скорости. |
| 4. Сервер и окно | Cargo fmt, Clippy и 12 тестов прошли. Проверены локальный HTTP, Host, X-Token, Range и передача пути через протокол экземпляра. |
| 5. Интерфейс | Cargo fmt, Clippy и 13 тестов прошли. Получены и просмотрены EN/RU-снимки 1200×780. Макет при 960×640 проверен в DOM. |
| 6. Документация и сборка | Добавлены README, CI, иконка, скрипт упаковки и лицензии. Повторные проверки включают материалы glTF, сжатый звук и перетаскивание. |

## Изменения по ходу работы

- Для звука использованы отдельные декодеры WAV, FLAC, Vorbis и MP3. У Symphonia лицензия MPL-2.0, которой нет в разрешённом списке. Для puremp3 выбрана лицензия MIT из двух предложенных автором.
- В Windows сканирование использует метаданные, уже возвращённые при перечислении папки. Первый замер занимал 291,68 мс на 2000 файлов.
- Перетаскивание работает с копиями, переданными браузером во временную папку приложения. Браузер даёт содержимое файлов и имена. Из перетащенной папки берутся только файлы первого уровня. Для открытия оригиналов и доступа к ресурсам в подпапках используется системный диалог.
- Сервер использует tiny_http и фиксированное число потоков. Декодирование идёт в потоках запросов, а волны кэшируются в памяти. Обычный запуск создаёт окно Edge в режиме приложения, --serve-only запускает только HTTP.

## Что осталось

- Полное отображение OBJ/MTL, бинарный PLY, полноценный matcap, расширенные свойства материалов glTF. Базовая текстура и цвет glTF подключены. При смешанных примитивах есть ограничения на обработку UV и нормалей.
- Лента использует значки для моделей, звука и шрифтов. Счётчик треугольников и длительность доступны в панели свойств выбранного файла. Настраиваемый лимит кэша, установка команды в контекстное меню и интеграция с Проводником по пробелу остались в работе.
- Демо содержит четыре процедурные текстуры, один OBJ, один WAV и JSON. Дополнительные DDS, модели и звук из брифа не добавлены. Тесты отдельно генерируют DDS и миллионный GLB.
- У декодеров есть ограничения размеров и перехват паники. Универсальный принудительный таймаут для каждого стороннего декодера отсутствует. Большая текстура уменьшается после декодирования, поэтому первый показ всё равно требует чтения полного изображения.
- Полная матрица усечений, вариантов DDS/PSD и всех форматов из брифа не проверена. Декодирование FLAC, Ogg Vorbis, OTF и WOFF2 на отдельных синтетических файлах не проверено. Синтетический TTF прошёл парсер, экран шрифтов не проверен.
- Обычное окно, холодный старт до видимого окна, системные диалоги, физическое перетаскивание мышью, воспроизведение на колонках, Windows 11, запуск на файлах владельца и удалённый GitHub Actions не проверены. Передача пути проверена между HTTP-клиентом и сервером в тесте. Два обычных процесса с окном не запускались.

## Локальные материалы проверки

Снимки интерфейса [EN](assets/preview-en.png) и [RU](assets/preview-ru.png).
## Реальный вывод Cargo

Фрагмент последнего прогона обычных проверок:

```text
cargo fmt
cargo clippy --all-targets -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 1.07s
cargo test
    Finished `test` profile [unoptimized + debuginfo] target(s) in 6.29s
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.07s
test synthetic_preview_timings ... ignored, Synthetic release benchmark
```

## Замеры ядра Rust

Команда: `cargo test --locked --release --target x86_64-pc-windows-msvc --test speed -- --ignored --nocapture`. Время генерации файлов исключено. Один прогон на локальном накопителе с кэшем ОС. GLB содержит сетку из миллиона треугольников. Миниатюры строились последовательно без дискового кэша.

```text
PNG 4096 decode: 27.16 ms
GLB 1M triangles parse: 84.12 ms
GLB binary serialization: 39.99 ms (48000175 bytes)
Folder 2,000 files scan: 2.48 ms
Folder scan plus first 8 thumbnails: 4.91 ms
test synthetic_preview_timings ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.77s
```

В предыдущем прогоне после оптимизации сканирование заняло 16,31 мс, а сканирование с восемью миниатюрами 18,76 мс. Конкретные значения зависят от кэша файловой системы и нагрузки.
## Финальный архив и headless Edge

```text
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --target x86_64-pc-windows-msvc --release --bin VaultPeek
    Finished `release` profile [optimized] target(s) in 1m 30s
cargo metadata --locked --format-version 1 --filter-platform x86_64-pc-windows-msvc
Collected 101 Cargo package notices and three 0.160.1.
Packaged VaultPeek-v1.0-win64.zip (3071078 bytes).
Verified 102 license folders and an identical executable.
Vault Peek 1.0.0
```

SHA-256 архива: `797E437F4B456C068A9F986BF398D29909C0EF6FE23AD4E2F1C0EEE65D962E06`.

Из архива извлечён exe и запущен с `--serve-only --demo`. Проверены встроенная страница, четыре вида превью и синтетическое событие перетаскивания файла. При первом захвате английского экрана Edge повторял части поверхности. Установка размеров поверхности через DevTools до навигации устранила артефакт.

```text
en screenshot 1200x780, 113582 bytes
en 960x640 {"viewport":[960,640],"page":[960,640],"image":true}
ru screenshot 1200x780, 117155 bytes
ru 960x640 {"viewport":[960,640],"page":[960,640],"image":true}
model preview rendered
audio preview rendered
text preview rendered
Synthetic browser file drop rendered
```

Реальный вывод браузерного замера для того же exe:

```text
Release process to loopback URL with demo generation: 60.22 ms
PNG 4096 navigation to first paint opportunity: 7210.30 ms
GLB 1M click to first paint opportunity: 1647.80 ms
PNG 4096 warm click to first paint opportunity: 880.80 ms
2,000 files forward request: 22.66 ms
2,000 files browser navigation to strip paint opportunity: 632.10 ms
2,000 files navigation to first 4 thumbnails paint opportunity: 646.10 ms
```

Цифры Edge включают работу интерфейса, а отметка показа снимается после двух кадров requestAnimationFrame в headless Edge с программным WebGL. Для первого PNG и списка начало отсчёта соответствует навигации на страницу. Для модели и повторного PNG начало соответствует нажатию в уже открытой ленте. Это приближение к моменту показа. Цели 300 мс для PNG и 200 мс для списка на стороне браузера не достигнуты. Rust уложился в 27,16 мс на декодирование и 2,48 мс на сканирование. Для первого показа больших растров сервер теперь ограничивает длинную сторону передаваемой копии до 1536 px. Холодный старт видимого окна не проверен. 60,22 мс измерены до публикации локального адреса.
