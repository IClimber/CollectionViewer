//! Розмір файла для людини.

const UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];

/// Розмір у найменшій одиниці, в якій число не більше за `unit_limit` (налаштування
/// `fileSizeUnitLimit`). Числа до десяти — з десятими: «1.1 MiB» і «1.9 MiB» — різні розміри.
#[must_use]
pub fn format(bytes: u64, unit_limit: u64) -> String {
    let (bytes, unit_limit) = (u128::from(bytes), u128::from(unit_limit));
    let (mut size, mut unit) = (1, 0);
    while bytes > unit_limit * size && unit + 1 < UNITS.len() {
        size *= 1024;
        unit += 1;
    }
    let tenths = (bytes * 10 + size / 2) / size;
    let number = if tenths < 100 && !tenths.is_multiple_of(10) {
        format!("{}.{}", tenths / 10, tenths % 10)
    } else {
        ((bytes + size / 2) / size).to_string()
    };
    format!("{number} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::format;

    #[test]
    fn a_size_is_shown_in_the_smallest_unit_that_fits() {
        assert_eq!(format(0, 1000), "0 B");
        assert_eq!(format(1000, 1000), "1000 B");
        assert_eq!(format(1001, 1000), "1 KiB");
        assert_eq!(format(1000 << 10, 1000), "1000 KiB");
        assert_eq!(format((1000 << 10) + 1, 1000), "1 MiB");
        assert_eq!(format(4_000_512, 1000), "3.8 MiB");
        assert_eq!(format(10_447_000, 1000), "10 MiB");
        assert_eq!(format(3 << 30, 4096), "3072 MiB");
        assert_eq!(format(u64::MAX, 1024), "16384 PiB");
    }
}
