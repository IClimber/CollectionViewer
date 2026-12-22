#!/bin/sh
# Так `cargo` запускає все, що зібрав. Усе з `cv-app`, крім самої програми, — тести й приклади
# з вікнами — іде на окремому екрані; решта запускається як є. Приклад на справжньому екрані:
# CV_SHOW=1 cargo run --package cv-app --example gallery
case "$CARGO_PKG_NAME:$1" in
cv-app:*/collection-viewer) ;;
cv-app:*)
    [ -n "$CV_SHOW" ] || exec "$(dirname "$0")/headless.sh" "$@"
    ;;
esac
exec "$@"
