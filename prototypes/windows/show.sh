#!/bin/sh
# Показує пробу на справжньому екрані. Запускає лише користувач, сам.
#
# Параметри: тека з мініатюрами, скільки плиток показати, затримка на файл у мілісекундах.
# Заміри прокрутки пишуться і в термінал, і в target/show.log.
here=$(dirname "$0")
if [ ! -d "$1" ]; then
    echo "Додай теку з мініатюрами: $0 <тека>" >&2
    exit 1
fi
PATH="$HOME/.cargo/bin:$PATH" cargo build --release --manifest-path "$here/Cargo.toml" || exit 1
CV_SHOW=1 "$here/target/release/windows" "$@" 2>&1 | tee "$here/target/show.log"
