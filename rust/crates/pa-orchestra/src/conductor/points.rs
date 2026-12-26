//! What a worker found that the whole project should know: proposed in its notes, taken up by the
//! app into the project's notebook and Tổng's, each with where it came from and when. They are
//! notes like the rest: hints, never orders.

/// Where a session proposes them.
const PROPOSED: &str = "## Điểm chung";
/// Where the app keeps what came from below; a conductor's own new notes do not lose it.
const TAKEN: &str = "## Điểm từ dưới";
const MAX_POINTS: usize = 30;
/// The most of one point that is taken.
const MAX_POINT_CHARS: usize = 300;
/// The most they take of a notebook, so its own notes keep most of the room.
const MAX_TAKEN_BYTES: usize = 3 * 1024;

/// The bulleted lines of one section.
fn bullets<'a>(text: &'a str, heading: &str) -> impl Iterator<Item = &'a str> {
    let section = text
        .lines()
        .skip_while(move |line| line.trim() != heading)
        .skip(1);
    let body = section.take_while(|line| !line.starts_with("## "));
    body.filter_map(|line| line.trim().strip_prefix("- "))
}

/// The points a session proposes in its notes.
#[must_use]
pub(crate) fn proposed(notes: &str) -> Vec<String> {
    let lines = bullets(notes, PROPOSED).take(MAX_POINTS);
    let short = lines.map(|line| line.chars().take(MAX_POINT_CHARS).collect::<String>());
    short.filter(|line| !line.is_empty()).collect()
}

/// What two points must not differ in to be two.
fn same(point: &str) -> String {
    let said = point
        .rsplit_once(" (nguồn: ")
        .map_or(point, |(said, _)| said);
    let words: Vec<String> = said.split_whitespace().map(str::to_lowercase).collect();
    words.join(" ")
}

/// The notebook without the section of the app.
fn own(notebook: &str) -> String {
    let mut inside = false;
    let kept = notebook.lines().filter(|line| {
        if line.starts_with("## ") {
            inside = line.trim() == TAKEN;
        }
        !inside
    });
    kept.collect::<Vec<_>>().join("\n").trim().to_owned()
}

/// The section, newest first, then the rest: what is cut when a notebook is full is the oldest.
fn joined(points: &[String], rest: &str) -> String {
    let mut section = String::new();
    for point in points.iter().take(MAX_POINTS) {
        let line = format!("\n- {point}");
        if section.len() + line.len() > MAX_TAKEN_BYTES {
            break;
        }
        section.push_str(&line);
    }
    if section.is_empty() {
        return rest.to_owned();
    }
    format!("{TAKEN}{section}\n\n{rest}").trim_end().to_owned()
}

/// The notebook with the points in it; one said before moves up with its newer source.
#[must_use]
pub(crate) fn take_up(notebook: &str, points: &[String], source: &str) -> String {
    let mut all: Vec<String> = Vec::new();
    let new = points
        .iter()
        .map(|point| format!("{point} (nguồn: {source})"));
    let old = bullets(notebook, TAKEN).map(str::to_owned);
    for point in new.chain(old) {
        if !all.iter().any(|one| same(one) == same(&point)) {
            all.push(point);
        }
    }
    joined(&all, &own(notebook))
}

/// A conductor's new notes, keeping what came from below into the old ones.
#[must_use]
pub(crate) fn carried(old: &str, new: &str) -> String {
    let taken: Vec<String> = bullets(old, TAKEN).map(str::to_owned).collect();
    if taken.is_empty() {
        return new.to_owned();
    }
    joined(&taken, &own(new))
}

/// `2026-12-26`, in UTC.
#[must_use]
pub(crate) fn date(ms: i64) -> String {
    // Days since 1970 into a calendar date, by eras of 400 years.
    let days = ms.div_euclid(86_400_000) + 719_468;
    let era = days.div_euclid(146_097);
    let day = days.rem_euclid(146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let of_year = day - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let date = of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{date:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_is_read_from_milliseconds() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(1_709_164_800_000), "2024-02-29");
        assert_eq!(date(1_798_243_200_000), "2026-12-26");
    }

    #[test]
    fn a_new_version_of_the_notes_keeps_what_came_from_below() {
        let old = take_up("## Mục tiêu\nsửa", &["cổng 3101".to_owned()], "Web");
        let kept = carried(&old, "## Mục tiêu\nmới");
        assert!(kept.contains("cổng 3101 (nguồn: Web)"), "{kept}");
        assert!(kept.contains("mới") && !kept.contains("sửa"), "{kept}");
        assert_eq!(carried("## Mục tiêu\nsửa", "mới"), "mới");
    }

    #[test]
    fn only_so_many_are_kept_newest_first() {
        let mut notebook = String::new();
        for n in 0..40 {
            notebook = take_up(&notebook, &[format!("điểm {n}")], "Web");
        }
        assert_eq!(bullets(&notebook, TAKEN).count(), MAX_POINTS);
        assert!(notebook.contains("điểm 39") && !notebook.contains("điểm 9 "));
    }
}
