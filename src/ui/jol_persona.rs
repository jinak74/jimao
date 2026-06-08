pub(crate) const LOCALE_COUNT: i32 = 38;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LocaleRow {
    pub(crate) text: String,
    pub(crate) locale: i32,
}

pub(crate) fn locale_rows(texts: impl IntoIterator<Item = (i32, String)>) -> Vec<LocaleRow> {
    let mut sorted: Vec<LocaleRow> = Vec::new();
    let mut leading: Vec<LocaleRow> = Vec::new();
    let mut texts: Vec<(i32, String)> = texts.into_iter().collect();
    texts.sort_by_key(|(locale, _)| std::cmp::Reverse(*locale));
    for (locale, text) in texts {
        let row = LocaleRow { text, locale };
        if locale < 2 {
            leading.insert(0, row);
        } else {

            let key = row.text.to_ascii_lowercase();
            let at = sorted
                .iter()
                .position(|other| other.text.to_ascii_lowercase() > key)
                .unwrap_or(sorted.len());
            sorted.insert(at, row);
        }
    }
    leading.extend(sorted);
    leading
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::locale_rows;

    #[test]
    fn locales_0_and_1_lead_and_the_rest_sort_by_name() {
        let rows = locale_rows([
            (0, "Unknown".to_owned()),
            (1, "Rest of World".to_owned()),
            (2, "United States".to_owned()),
            (3, "Canada".to_owned()),
            (4, "united Kingdom".to_owned()),
            (5, "Germany".to_owned()),
        ]);
        let order: Vec<i32> = rows.iter().map(|row| row.locale).collect();
        assert_eq!(order, [0, 1, 3, 5, 4, 2]);
    }
}
