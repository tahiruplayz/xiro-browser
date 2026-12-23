//! Calendar dates without a date library (UTC).

/// `YYYY-MM-DD` of a time in milliseconds since the Unix epoch.
pub fn date_label(ms: i64) -> String {
    // Howard Hinnant's civil-from-days algorithm.
    let days = ms.div_euclid(86_400_000) + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let mp = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::date_label;

    #[test]
    fn known_dates() {
        assert_eq!(date_label(0), "1970-01-01");
        assert_eq!(date_label(951_782_400_000), "2000-02-29");
        assert_eq!(date_label(1_798_675_200_000), "2026-12-31");
        assert_eq!(date_label(1_798_761_599_999), "2026-12-31");
        assert_eq!(date_label(1_798_761_600_000), "2027-01-01");
    }
}
