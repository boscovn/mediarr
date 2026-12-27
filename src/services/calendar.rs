use chrono::{DateTime, Duration, NaiveDate, Utc};

use crate::db::media::{CalendarEpisodeItem, Movie};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalendarFeedKind {
    All,
    Tv,
    Movie,
}

impl CalendarFeedKind {
    pub fn from_query(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            Some("tv") => Self::Tv,
            Some("movie") => Self::Movie,
            _ => Self::All,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Tv => "tv",
            Self::Movie => "movie",
        }
    }
}

/// Escapes a text property value per RFC 5545 Section 3.3.11.
pub fn escape_ics_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push_str("\\n");
            }
            '\n' => out.push_str("\\n"),
            other => out.push(other),
        }
    }
    out
}

/// Folds a single iCalendar content line to <= 75 UTF-8 octets per RFC 5545 Section 3.1.
fn push_folded_line(buf: &mut String, line: &str) {
    const MAX_OCTETS: usize = 75;
    if line.len() <= MAX_OCTETS {
        buf.push_str(line);
        buf.push_str("\r\n");
        return;
    }

    let mut remaining = line;
    let mut first = true;
    while !remaining.is_empty() {
        let limit = if first { MAX_OCTETS } else { MAX_OCTETS - 1 };
        if !first {
            buf.push(' ');
        }
        if remaining.len() <= limit {
            buf.push_str(remaining);
            buf.push_str("\r\n");
            break;
        }
        let mut split = limit;
        while split > 0 && !remaining.is_char_boundary(split) {
            split -= 1;
        }
        if split == 0 {
            split = remaining
                .chars()
                .next()
                .map(char::len_utf8)
                .unwrap_or(remaining.len());
        }
        buf.push_str(&remaining[..split]);
        buf.push_str("\r\n");
        remaining = &remaining[split..];
        first = false;
    }
}

fn parse_ymd(raw: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(raw.trim(), "%Y-%m-%d").ok()
}

/// Renders an RFC 5545 iCalendar (`.ics`) document for upcoming/recent tracked TV episodes and movies.
pub fn render_icalendar(
    episodes: &[CalendarEpisodeItem],
    movies: &[Movie],
    kind: CalendarFeedKind,
    base_url: &str,
    now: DateTime<Utc>,
) -> String {
    let mut out = String::with_capacity(2048);
    let dtstamp = now.format("%Y%m%dT%H%M%SZ").to_string();
    let trimmed_base = base_url.trim().trim_end_matches('/');

    let cal_name = match kind {
        CalendarFeedKind::All => "Mediarr Calendar",
        CalendarFeedKind::Tv => "Mediarr TV Calendar",
        CalendarFeedKind::Movie => "Mediarr Movies Calendar",
    };

    push_folded_line(&mut out, "BEGIN:VCALENDAR");
    push_folded_line(&mut out, "VERSION:2.0");
    push_folded_line(&mut out, "PRODID:-//Mediarr//Calendar//EN");
    push_folded_line(&mut out, "CALSCALE:GREGORIAN");
    push_folded_line(&mut out, "METHOD:PUBLISH");
    push_folded_line(
        &mut out,
        &format!("X-WR-CALNAME:{}", escape_ics_text(cal_name)),
    );

    if kind != CalendarFeedKind::Movie {
        for ep in episodes {
            let Some(start) = parse_ymd(&ep.air_date) else {
                continue;
            };
            let end = start + Duration::days(1);
            let code = format!("S{:02}E{:02}", ep.season_number, ep.episode_number);
            let summary = if ep.episode_title.trim().is_empty() {
                format!("{} — {code}", ep.show_title)
            } else {
                format!("{} — {code}: {}", ep.show_title, ep.episode_title.trim())
            };
            let mut desc = format!("TV Episode ({code}) · Status: {}", ep.status);
            if !trimmed_base.is_empty() {
                desc.push_str(&format!("\n{trimmed_base}/tv/{}", ep.tmdb_id));
            }

            push_folded_line(&mut out, "BEGIN:VEVENT");
            push_folded_line(
                &mut out,
                &format!(
                    "UID:mediarr-tv-{}-s{:02}e{:02}@mediarr",
                    ep.tmdb_id, ep.season_number, ep.episode_number
                ),
            );
            push_folded_line(&mut out, &format!("DTSTAMP:{dtstamp}"));
            push_folded_line(
                &mut out,
                &format!("DTSTART;VALUE=DATE:{}", start.format("%Y%m%d")),
            );
            push_folded_line(
                &mut out,
                &format!("DTEND;VALUE=DATE:{}", end.format("%Y%m%d")),
            );
            push_folded_line(&mut out, &format!("SUMMARY:{}", escape_ics_text(&summary)));
            push_folded_line(&mut out, &format!("DESCRIPTION:{}", escape_ics_text(&desc)));
            push_folded_line(&mut out, "CATEGORIES:TV");
            if !trimmed_base.is_empty() {
                push_folded_line(&mut out, &format!("URL:{trimmed_base}/tv/{}", ep.tmdb_id));
            }
            push_folded_line(&mut out, "END:VEVENT");
        }
    }

    if kind != CalendarFeedKind::Tv {
        for m in movies {
            let Some(rel_raw) = m.release_date.as_deref() else {
                continue;
            };
            let Some(start) = parse_ymd(rel_raw) else {
                continue;
            };
            let end = start + Duration::days(1);
            let summary = match m.year {
                Some(y) => format!("{} ({y})", m.title),
                None => m.title.clone(),
            };
            let mut desc = format!("Movie · Status: {}", m.status);
            let overview = m.overview.trim();
            if !overview.is_empty() {
                let snippet: String = overview.chars().take(240).collect();
                desc.push_str(&format!("\n{snippet}"));
            }
            if !trimmed_base.is_empty() {
                desc.push_str(&format!("\n{trimmed_base}/movie/{}", m.tmdb_id));
            }

            push_folded_line(&mut out, "BEGIN:VEVENT");
            push_folded_line(
                &mut out,
                &format!("UID:mediarr-movie-{}@mediarr", m.tmdb_id),
            );
            push_folded_line(&mut out, &format!("DTSTAMP:{dtstamp}"));
            push_folded_line(
                &mut out,
                &format!("DTSTART;VALUE=DATE:{}", start.format("%Y%m%d")),
            );
            push_folded_line(
                &mut out,
                &format!("DTEND;VALUE=DATE:{}", end.format("%Y%m%d")),
            );
            push_folded_line(&mut out, &format!("SUMMARY:{}", escape_ics_text(&summary)));
            push_folded_line(&mut out, &format!("DESCRIPTION:{}", escape_ics_text(&desc)));
            push_folded_line(&mut out, "CATEGORIES:Movie");
            if !trimmed_base.is_empty() {
                push_folded_line(&mut out, &format!("URL:{trimmed_base}/movie/{}", m.tmdb_id));
            }
            push_folded_line(&mut out, "END:VEVENT");
        }
    }

    push_folded_line(&mut out, "END:VCALENDAR");
    out
}
