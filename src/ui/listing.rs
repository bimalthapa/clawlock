//! What the vault list shows: categories with counts, search, sort, and
//! "updated 3 days ago" text. Pure functions, no UI.

use clawlock::vault::PasswordEntry;

/// A sidebar filter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Filter {
    All,
    Category(String),
    /// Entries with no category.
    Uncategorized,
}

impl Filter {
    pub fn label(&self) -> &str {
        match self {
            Filter::All => "All entries",
            Filter::Category(name) => name,
            Filter::Uncategorized => "Uncategorized",
        }
    }

    fn matches(&self, entry: &PasswordEntry) -> bool {
        let category = entry.category.trim();
        match self {
            Filter::All => true,
            Filter::Category(name) => category.eq_ignore_ascii_case(name),
            Filter::Uncategorized => category.is_empty(),
        }
    }
}

/// Sidebar items with counts: All, then categories A–Z, then Uncategorized if any.
/// Categories that differ only in case are counted together.
pub fn filters(entries: &[PasswordEntry]) -> Vec<(Filter, usize)> {
    let mut categories: Vec<(String, usize)> = Vec::new();
    let mut uncategorized = 0;
    for entry in entries {
        let category = entry.category.trim();
        if category.is_empty() {
            uncategorized += 1;
        } else if let Some(slot) = categories.iter_mut().find(|(c, _)| c.eq_ignore_ascii_case(category)) {
            slot.1 += 1;
        } else {
            categories.push((category.to_string(), 1));
        }
    }
    categories.sort_by_key(|(c, _)| c.to_lowercase());

    let mut out = vec![(Filter::All, entries.len())];
    out.extend(categories.into_iter().map(|(c, n)| (Filter::Category(c), n)));
    if uncategorized > 0 {
        out.push((Filter::Uncategorized, uncategorized));
    }
    out
}

/// Entries in `filter` matching every word of `query` (in title, username,
/// website or notes, ignoring case), sorted by title.
pub fn visible<'a>(entries: &'a [PasswordEntry], filter: &Filter, query: &str) -> Vec<&'a PasswordEntry> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let mut out: Vec<&PasswordEntry> = entries
        .iter()
        .filter(|e| filter.matches(e))
        .filter(|e| {
            let hay = format!("{}\n{}\n{}\n{}", e.title, e.username, e.website, e.notes).to_lowercase();
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .collect();
    out.sort_by(|a, b| {
        a.title
            .to_lowercase()
            .cmp(&b.title.to_lowercase())
            .then_with(|| a.username.to_lowercase().cmp(&b.username.to_lowercase()))
    });
    out
}

/// "just now", "5 minutes ago", "yesterday", "3 days ago", else a date.
pub fn relative_time(then_millis: i64, now_millis: i64) -> String {
    let secs = (now_millis - then_millis).max(0) / 1000;
    let plural = |n: i64, unit: &str| format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" });
    match secs {
        0..60 => "just now".into(),
        60..3_600 => plural(secs / 60, "minute"),
        3_600..86_400 => plural(secs / 3_600, "hour"),
        86_400..172_800 => "yesterday".into(),
        172_800..2_592_000 => plural(secs / 86_400, "day"),
        _ => chrono::DateTime::from_timestamp_millis(then_millis)
            .map(|d| d.with_timezone(&chrono::Local).format("%-d %b %Y").to_string())
            .unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(title: &str, user: &str, category: &str) -> PasswordEntry {
        PasswordEntry {
            id: title.into(),
            title: title.into(),
            username: user.into(),
            website: format!("{}.com", title.to_lowercase()),
            category: category.into(),
            notes: String::new(),
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn filters_count_categories_case_insensitively() {
        let entries = vec![
            entry("GitHub", "a", "Work"),
            entry("Bank", "b", "finance"),
            entry("Slack", "c", "work "),
            entry("Wi-Fi", "d", ""),
        ];
        assert_eq!(
            filters(&entries),
            vec![
                (Filter::All, 4),
                (Filter::Category("finance".into()), 1),
                (Filter::Category("Work".into()), 2),
                (Filter::Uncategorized, 1),
            ]
        );
    }

    #[test]
    fn no_uncategorized_item_when_every_entry_has_a_category() {
        let entries = vec![entry("GitHub", "a", "Work")];
        assert!(!filters(&entries).iter().any(|(f, _)| *f == Filter::Uncategorized));
    }

    #[test]
    fn visible_filters_searches_and_sorts() {
        let entries = vec![
            entry("slack", "me@work.com", "Work"),
            entry("GitHub", "octo", "Work"),
            entry("Bank", "me@home.com", "Finance"),
        ];
        let titles = |v: Vec<&PasswordEntry>| v.iter().map(|e| e.title.clone()).collect::<Vec<_>>();

        assert_eq!(titles(visible(&entries, &Filter::All, "")), ["Bank", "GitHub", "slack"]);
        assert_eq!(titles(visible(&entries, &Filter::Category("work".into()), "")), ["GitHub", "slack"]);
        // Every word must match, in any field.
        assert_eq!(titles(visible(&entries, &Filter::All, "ME work")), ["slack"]);
        assert_eq!(titles(visible(&entries, &Filter::All, "github.com")), ["GitHub"]);
        assert!(visible(&entries, &Filter::Category("Finance".into()), "octo").is_empty());
    }

    #[test]
    fn relative_times() {
        let now = 1_000_000_000_000;
        assert_eq!(relative_time(now - 5_000, now), "just now");
        assert_eq!(relative_time(now - 60_000, now), "1 minute ago");
        assert_eq!(relative_time(now - 7_200_000, now), "2 hours ago");
        assert_eq!(relative_time(now - 90_000_000, now), "yesterday");
        assert_eq!(relative_time(now - 3 * 86_400_000, now), "3 days ago");
        assert!(relative_time(now - 40 * 86_400_000, now).contains("2001"));
        // Clock skew: a future time is "just now", not negative.
        assert_eq!(relative_time(now + 10_000, now), "just now");
    }
}
