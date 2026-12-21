//! Розмір файла для людини.

const UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];

/// Розмір у найменшій одиниці, в якій число не більше за `unit_limit` (налаштування
/// `fileSizeUnitLimit`). Неповна одиниця рахується за цілу.
#[must_use]
pub fn format(bytes: u64, unit_limit: u64) -> String {
    let mut size = bytes;
    let mut unit = 0;
    while size > unit_limit && unit + 1 < UNITS.len() {
        size = size.div_ceil(1024);
        unit += 1;
    }
    format!("{size} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::format;

    #[test]
    fn a_size_is_shown_in_the_smallest_unit_that_fits() {
        assert_eq!(format(0, 4096), "0 B");
        assert_eq!(format(4096, 4096), "4096 B");
        assert_eq!(format(4097, 4096), "5 KiB");
        assert_eq!(format(3 << 30, 4096), "3072 MiB");
        assert_eq!(format(u64::MAX, 1024), "16384 PiB");
    }
}
