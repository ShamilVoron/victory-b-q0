# VIctory B diagnostics

Исходники диагностического снимка стабильной сборки B. Добавлены отключаемые
счётчики DirectStorage и медленных отправок команд CPU, чтобы сопоставить
долгие кадры с конкретными запросами и этапами работы. Это сборка для замеров;
её производительность в игре ещё не подтверждена.

Репозиторий не содержит файлов игры, сохранений, шейдерных кешей и подготовленных
паков. Для запуска нужны собственные файлы игры. [Правила состава исходников](docs/asset-policy.md).

## Сборка для Windows

Нужны MSVC Build Tools и Rust из закреплённого `rust-toolchain.toml` (1.98.1).
Из корня репозитория:

```powershell
powershell -File scripts/build-launcher.ps1 -Package -Diagnostics
```

Команда собирает `Foxhound.exe` и диагностический `victory.exe`, затем создаёт
`target/foxhound-b-diagnostics-windows-x64.zip`. Оба EXE, `README.txt`, лицензия
и описание счётчиков входят в архив. GitHub CI запускает ту же упаковку и
прикладывает ZIP как артефакт проверки. Можно собрать только слой:

```powershell
powershell -File scripts/build-b-diagnostics.ps1
```

Результат: `target/diag/victory.exe`. Готовые EXE и ZIP лежат в `target` и не
входят в Git.

## Запуск и логирование

Распакуйте Windows ZIP и запустите `Foxhound.exe` рядом с `victory.exe`.
Лаунчер попросит указать папку ваших файлов игры. Для замера задайте переменные
окружения до запуска лаунчера:

```powershell
$env:VICTORY_DSTORAGE_LOG = 'D:\logs\dstorage.tsv'
$env:VICTORY_DSTORAGE_WAIT_LOG = '1'
$env:VICTORY_PRESENT_TIMING = '1'
$env:VICTORY_SLOW_SUBMIT_US = '80000'
.\Foxhound.exe
```

Папку `D:\logs` нужно создать заранее или указать другую доступную папку.
Описание записей `R/S/P/W/Q/U`, их единиц измерения и ограничений есть в
[руководстве по счётчикам](docs/b-diagnostics.md). Для сравнения со стабильной B
используйте одинаковый маршрут, сохранение, кеш, пак и способ прогрева.

## Проверки и происхождение

Локально прошли сборка Windows ZIP, 20 тестов DirectStorage, Clippy и проверка
состава исходников. В полном унаследованном наборе есть аппаратно-зависимые
падения; три GPU-теста воспроизвелись и на исходном B. Полный набор виден в CI,
но не блокирует диагностический пакет. Подробности в
[статусе проверки](docs/b-diagnostics.md#validation-status).

Снимок основан на исходниках foxhound, ответвления
[VIctory](https://github.com/Marvisak/VIctory), и сохраняет лицензию
[GPL-3.0-or-later](LICENSE). [Прежний большой README](docs/README-foxhound-inherited.md)
оставлен как справочный материал. Старый тег `v2026.11.29` этого репозитория
относится к другой сборке и не является выпуском B diagnostics.
