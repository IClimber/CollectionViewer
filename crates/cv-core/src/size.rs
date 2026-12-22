//! Розмір файла для людини.

const UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];

/// Скільки одиниць розміру показувати, доки не перейти до наступної.
const UNIT_LIMIT: u128 = 1000;

/// Розмір у найменшій одиниці, в якій число не більше за [`UNIT_LIMIT`]. Числа до десяти — з
/// десятими: «1.1 MiB» і «1.9 MiB» — різні розміри.
#[must_use]
pub fn format(bytes: u64) -> String {
    let bytes = u128::from(bytes);
    let (mut size, mut unit) = (1, 0);
    while bytes > UNIT_LIMIT * size && unit + 1 < UNITS.len() {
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
        assert_eq!(format(0), "0 B");
        assert_eq!(format(1000), "1000 B");
        assert_eq!(format(1001), "1 KiB");
        assert_eq!(format(1000 << 10), "1000 KiB");
        assert_eq!(format((1000 << 10) + 1), "1 MiB");
        assert_eq!(format(4_000_512), "3.8 MiB");
        assert_eq!(format(10_447_000), "10 MiB");
        assert_eq!(format(3 << 30), "3 GiB");
        assert_eq!(format(u64::MAX), "16384 PiB");
    }
}
