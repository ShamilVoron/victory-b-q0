# Эталон B Q0

Это отдельная копия запечатанного эмулятора. Файл `G:\Victory-Test-Runs\ssd-adaptive\B-STABLE-0838-SEALED\victory-B-Q0.exe` не изменялся: сюда скопированы те же байты.

SHA-256 `victory-B-Q0.exe`:

```
17F9DD152B16F1A35A157382D5D57CA5207C64DDDF6ADAFC8DFA82A4EB3FFD6F
```

Размер 15 470 080 байт. Сборка снята 29 ноября 2026, 07:36. Имя в утренних прогонах — `victory-timeline.exe`, байты те же: кэш пайплайнов драйвера NVIDIA привязан к имени exe.

## Железо, на котором снят эталон

- Процессор: AMD Ryzen 7 5700X, 8 ядер / 16 потоков
- Основная карта: NVIDIA GeForce RTX 5060, 8 ГБ
- Вторая карта: NVIDIA GeForce RTX 3050, 6 ГБ, только вспомогательные текстуры
- Память: 40 ГБ
- Игра и тестовые данные на SSD/NVMe
- Windows 10/11, профиль консоли Xbox Series S, ограничение 30 кадров/с, DLSS выключен

## Как собраны эти байты

Диагностическая сборка утреннего дерева foxhound/victory:

```powershell
cargo build --profile diag -p victory --features diagnostics
```

Команда запускалась из `house-agent-ssd-adaptive-source`. Профиль `diag` наследует `release` и включает feature `diagnostics`. Компилятор той машины: rustc 1.98.1, цель `x86_64-pc-windows-msvc`. Готовый файл `target\diag\victory.exe` скопирован под именем `victory-B-Q0.exe` и больше не пересобирался.

Сегодняшнее утреннее дерево уже не совпадает с этими байтами. Повторный `cargo build` даст другой exe. Этот пакет хранит запечатанные байты, а не исходники.

## Что входит в запуск

`Run-Etalon.ps1` поднимает те же байты с утренним профилем поверх `scripts\play-foxhound.ps1`.

Постоянно в скрипте запуска, профиль Series S:

- `VICTORY_THIN=1` без `VICTORY_THIN_QUANTUM`
- `VICTORY_RELAY=2`, `VICTORY_RELAY_COPY=1`, `VICTORY_WIDE_BACK=1`
- `VICTORY_BOUNDED_READBACK=1`
- `VICTORY_CARD_STEPS=2`, `VICTORY_CARD_REHASH_RUNS=1`, `VICTORY_JOIN_COPIES=1`, `VICTORY_JOIN_PARTS=8`
- `VICTORY_SOFT_VIEWS=copies`
- `VICTORY_FAULT_UNLOCKED=1`
- `VICTORY_WC_NO_BACK=1` для записей шейдеров крупнее 1024 КБ
- `VICTORY_HELPER_PRIORITY=1`, `VICTORY_WIDE_THREADS=6`, `VICTORY_LAND_THREADS=4`
- `VICTORY_RECHECK_SOON=0`
- `VICTORY_AUX_TEXTURES=1` на RTX 3050
- `VICTORY_LIST_RECYCLE_ASIDE=1`, `VICTORY_FRONT_LONG_FIRST=1`
- `VICTORY_PANEL=1` (оверлей кадров, F3)
- уровни текстур по запросу выключены: `VICTORY_LEVELS_ON_DEMAND=0`

Утренний замер дополнительно писал timeline карты в 180/300/420 секунд. На кадр это не влияет, в этот запускатель не включено.

Игра в пакет не входит. Нужен свой `game_scarlett_master.exe`.

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\Run-Etalon.ps1 -GameExe 'D:\path\game_scarlett_master.exe'
```

Подготовленный zlib DirectStorage (90 МБ, CRC индекса `3727650418`) в git не кладётся. Если он есть локально:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\Run-Etalon.ps1 `
  -GameExe 'D:\path\game_scarlett_master.exe' `
  -PreparedZlib 'G:\Victory-SSD-prefetch-bench\prepared-zlib-ab28c440c31dd9ba-2e3ddc7c36d0f051.bin'
```

Книга пайплайнов `known-shaders.bin` (190 МБ) остаётся только в запечатанной папке. GitHub не принимает файл больше 100 МБ. Без неё первый запуск докомпилирует пайплайны и будет дёргаться.

`Run-B-Stable-Q0.ps1` внутри запечатанной папки сейчас перенаправляет на другой билд (SOG). Для этих байт нужен `Run-Etalon.ps1` из этой папки.

## Что измерено на этих байтах

Лог `foxhound-20261130-171653.log`, тот же exe, `RECHECK_SOON=0`, после прогрева. Секундные окна:

- весь геймплей, 308 окон: 13.6 кадра/с, 81.2 мс
- легче 5000 draw, 134 окна: 17.2 кадра/с, 62.1 мс
- 5000 draw и больше, 174 окна, в среднем 8757 draw: 10.9 кадра/с, 95.9 мс
- на тяжёлых окнах карта занята работой около 8.6 мс и около 27 мс ждёт процессор

Опорный тяжёлый дом утреннего лога `foxhound-20261129-083730.log`, около 05:43: кадр около 122 мс, карта занята на 96–99 %, обновления буферов 18–21 мс. Это другой баланс, чем вечерний лог 171653.

До этой сборки обычный кадр у дома был около 196–197 мс. Крупнейший оставленный в этих байтах шаг — программный учёт отображений памяти (`VICTORY_SOFT_VIEWS=copies`): в сопоставимом сравнении около 4.5 кадра/с перешли в 9.

## Чего в этих байтах нет

Отдельные exe и пакеты флагов, которые на этом железе не стали быстрее того же тяжёлого кадра и в печать не вошли:

- ignore-clean, хеш `FF1B29B8…`: тяжёлые секунды 99.8 мс против 96.2 у Q0
- bulk-clean: тяжёлые секунды 113.5 мс, p95 207.6
- пакет `GUARD_BATCH` + `SUBMIT_SPLIT` + `OFF_LINE`: короткий замер около 85–89 мс на другом exe, на длинном доме не принят; по одному флагу выигрыш не повторился
- приоритет хелперов 0 и пулы 4/2/4, прогон 1 декабря 2026: 19 тяжёлых секунд, среднее 120.8 мс
- `VICTORY_THIN_QUANTUM` (Q=2) вырезан: ломал стабильность B

Правка остаётся в эталоне только если тот же тяжёлый дом быстрее и картинка цела. Один рычаг за прогон.
