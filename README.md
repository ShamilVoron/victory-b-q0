# VIctory

Слой совместимости Xbox Series: игра для консоли запускается на Windows из файлов, которые вы указываете сами. Это рабочее дерево на Rust. В репозитории нет файлов игры, сохранений и кэша шейдеров.

Лицензия GPL-3.0. Текст: [LICENSE](LICENSE). Что сюда нельзя класть: [docs/asset-policy.md](docs/asset-policy.md).

Готовый файл лежит в [релизах](https://github.com/ShamilVoron/victory-b-q0/releases), не в дереве исходников. Исходники собираются отдельно и дают новый `victory.exe`.

## На каком компьютере это запускалось

| | |
|---|---|
| Система | Windows, 64 бита |
| Процессор | AMD Ryzen 7 5700X, 8 ядер / 16 потоков |
| Видеокарта | NVIDIA GeForce RTX 5060, 8 ГБ |
| Вторая видеокарта | NVIDIA GeForce RTX 3050, 6 ГБ, только вспомогательные текстуры |
| Память | 40 ГБ |
| Диск | SSD |

Профиль запуска: консоль Series S, потолок 30 кадров у самой игры, DLSS выключен. Две карты заданы по имени в `Play-Build.cmd`. Если имена в диспетчере устройств другие, поменяйте там `VICTORY_ADAPTER` и `VICTORY_AUX_ADAPTER`.

## Как запустить

1. Скачайте `victory-build.exe` из [релиза v2026.11.29](https://github.com/ShamilVoron/victory-b-q0/releases/tag/v2026.11.29) и положите его в эту папку, рядом с `Play-Build.cmd`.
   SHA-256: `17F9DD152B16F1A35A157382D5D57CA5207C64DDDF6ADAFC8DFA82A4EB3FFD6F`.
2. Укажите папку своего дампа. В ней должен лежать `game_scarlett_master.exe`. В PowerShell:

   ```powershell
   $env:VICTORY_GAME_DIR = 'D:\путь\к\папке'
   .\Play-Build.cmd
   ```

   Если переменную не задать, скрипт ищет `..\Game` относительно этой папки. Чужой дамп в репозиторий не входит.
3. Первый запуск сам переводит шейдеры и собирает конвейеры, которые игра уже запрашивала. Это занимает минуты и пишется в локальный кэш. Следующие запуски этот список берут готовым.
4. Игра стартует с `--console series-s`.

Тот же профиль из PowerShell, без cmd:

```powershell
.\scripts\play-build.ps1 -Exe 'D:\путь\к\папке\game_scarlett_master.exe'
```

`-NoPrepare` пропускает перевод шейдеров и прогрев. `-PrepareOnly` делает только их и игру не открывает.

`Play-VIctory.cmd` в этой папке — исходный скрипт pareto-residency. Он ищет другой exe и по умолчанию включает подгрузку уровней текстур по требованию. Для этой сборки нужен `Play-Build.cmd`.

## Что выставляет Play-Build

Скрипт задаёт окружение и запускает `victory-build.exe`. Если файла рядом нет, берётся `target\diag\victory.exe`, затем `target\release\victory.exe`.

Кэш этой сборки: `%LOCALAPPDATA%\VIctory\cache-build`. Лог скрипта PowerShell: `%LOCALAPPDATA%\victory\logs`.

| Переменная | Значение | Зачем |
|---|---|---|
| `VICTORY_ADAPTER` | NVIDIA GeForce RTX 5060 | основная карта |
| `VICTORY_AUX_ADAPTER` | NVIDIA GeForce RTX 3050 | вторая карта |
| `VICTORY_AUX_TEXTURES` | 1 | текстуры можно держать на второй карте |
| `VICTORY_WIDE_THREADS` | 6 | потоки широкой проверки памяти |
| `VICTORY_LAND_THREADS` | 4 | потоки посадки буферов |
| `VICTORY_HELPER_PRIORITY` | 1 | служебные потоки слоя выше обычного приоритета |
| `VICTORY_BOUNDED_READBACK` | 1 | обратное чтение с карты ограниченным проходом |
| `VICTORY_RECHECK_SOON` | 0 | не ставить скорую повторную проверку |
| `VICTORY_LEVELS_ON_DEMAND` | 0 | уровни детализации текстур не откладывать |
| `VICTORY_SOFT_VIEWS` | copies | копии отображения страниц без лишних видов Windows |
| `VICTORY_TEXTURE_POOL` | 1 | пул текстур |
| `VICTORY_TEXTURE_NO_WAIT` | 1 | не ждать текстуру, которой ещё нет |
| `VICTORY_PANEL` | 1 | панель счётчиков |
| `VICTORY_PIPELINE_BOOK` | 1 | записывать конвейеры, чтобы прогрев собрал их заранее |

Рядом с этим скрипт включает тонкую запись команд, окно косвенных вызовов, пул текстур без заранее собранных блоков, раннюю проверку глубины и оценку непрямого света без трассировки лучей самой игры (`VICTORY_AMBIENT=0.8`, `VICTORY_AMBIENT_AIR=1.5`, `VICTORY_AMBIENT_SPECULAR=1`). Два прохода из игры выключены через `VICTORY_LEAVE_OUT`: дефрагментация кучи декалей и тепловая дымка.

DLSS и генерация кадров в этом профиле не включаются. Отдельный скрипт `scripts\play-foxhound.ps1` в дереве рассчитан на другой профиль (Series X и DLSS) и к этой сборке не относится.

## Папки

| Путь | Что внутри |
|---|---|
| `apps/victory` | программа: запуск, перевод шейдеров, прогрев, разбор |
| `crates/victory-core` | настройки, журнал, запрет класть данные игры в дерево |
| `crates/victory-pe` | чтение PE32+ и библиотек импорта |
| `crates/victory-loader` | подготовка, отображение и старт образа игры |
| `crates/victory-hle` | консольные API на Windows, в том числе DirectStorage и память |
| `crates/victory-gpu` | объекты D3D12.X, командные списки и память карты |
| `crates/victory-shader` | шейдеры консоли в шейдеры этой машины |
| `crates/victory-formats` | раскладки текстур, BCPack, звук |
| `crates/victory-pipeline` | преобразователь и кэш по содержимому |
| `crates/victory-game` | форматы конкретного тайтла |
| `launcher` | исходник лаунчера Foxhound |
| `scripts` | `play-build.ps1` и остальные сценарии запуска |
| `docs` | заметки, которые лежат вместе с исходниками |
| `tests`, `xtask` | тесты и проверка политики файлов |
| `Play-Build.cmd` | запуск этой сборки |
| `Play-VIctory.cmd` | исходный скрипт pareto-residency |

Схема вызовов: [docs/architecture.md](docs/architecture.md).

`target\` после сборки в git не входит. Туда же нельзя класть дамп: файл `.victory-root` запрещает инструментам писать данные игры ниже корня.

## Собрать самому

Нужны Rust и C++ Build Tools Visual Studio. Версия компилятора зафиксирована в `rust-toolchain.toml`: канал `1.98.1`, цель `x86_64-pc-windows-msvc`.

Один раз:

```powershell
winget install Rustlang.Rustup
winget install Microsoft.VisualStudio.2022.BuildTools --override "--add Microsoft.VisualStudio.Workload.VCTools --includeRecommended --passive"
```

Закройте окно и откройте новое, чтобы `cargo` был в пути. Если PowerShell не даёт запускать скрипты:

```powershell
Set-ExecutionPolicy -Scope CurrentUser RemoteSigned
```

Сборка с диагностикой, тот же профиль, что у выложенного файла:

```powershell
cargo build --profile diag -p victory --features diagnostics
```

Результат: `target\diag\victory.exe`. Обычная сборка без диагностики:

```powershell
cargo build --release --locked -p victory
```

Результат: `target\release\victory.exe`.

Файл из релиза — это тот `victory-build.exe`, который запускался на машине из таблицы выше. Повторная компиляция этого дерева даёт новый exe. Хеш из релиза относится только к скачанному файлу.

## Лицензия

GPL-3.0 или новее, см. [LICENSE](LICENSE). К Microsoft и NVIDIA проект не относится.
