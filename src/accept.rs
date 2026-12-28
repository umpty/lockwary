//! The list of findings that people looked at and accepted, each with a
//! reason and an end date. It counts only when it comes from the base.

use crate::finding::Check;
use crate::tomlv;
use crate::value::{Value, field_text};

pub(crate) const ACCEPT_FILE: &str = ".lockwary.toml";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) file: String,
    pub(crate) check: Check,
    pub(crate) package: String,
    pub(crate) version: String,
    pub(crate) after: String,
    pub(crate) reason: String,
    pub(crate) until: String,
}

const FIELDS: [&str; 7] = [
    "file", "check", "package", "version", "after", "reason", "until",
];

pub(crate) fn parse(text: &str) -> Result<Vec<Entry>, String> {
    let tree = tomlv::parse(text).map_err(|error| format!("{error:?}"))?;
    let Some(map) = tree.root.map() else {
        return Err("not a table".into());
    };
    for entry in &map.entries {
        if entry.key != "accept" {
            return Err(format!(
                "unknown key {:?}, only [[accept]] is read",
                entry.key
            ));
        }
    }
    let mut out = Vec::new();
    for item in map.get("accept").and_then(Value::list).unwrap_or_default() {
        let Some(table) = item.map() else {
            return Err("accept is not a list of tables".into());
        };
        for entry in &table.entries {
            if !FIELDS.contains(&entry.key.as_str()) {
                return Err(format!(
                    "line {}: unknown field {:?}",
                    entry.line, entry.key
                ));
            }
        }
        let get = |name: &str| -> Result<String, String> {
            field_text(item, name)
                .map(str::to_owned)
                .ok_or_else(|| format!("line {}: [[accept]] needs {name}", table.line))
        };
        let check_id = get("check")?;
        let check = Check::from_id(&check_id)
            .ok_or_else(|| format!("line {}: unknown check {check_id:?}", table.line))?;
        let until = get("until")?;
        if days(&until).is_none() {
            return Err(format!(
                "line {}: until must be a date like 2027-03-01",
                table.line
            ));
        }
        let reason = get("reason")?;
        if reason.trim().is_empty() {
            return Err(format!("line {}: reason must not be empty", table.line));
        }
        out.push(Entry {
            file: get("file")?,
            check,
            package: get("package")?,
            version: field_text(item, "version").unwrap_or("").to_owned(),
            after: get("after")?,
            reason,
            until,
        });
    }
    Ok(out)
}

/// Days since 1970-01-01 of a date written as YYYY-MM-DD.
pub(crate) fn days(date: &str) -> Option<i64> {
    let mut parts = date.split('-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || year.len() != 4 || month.len() != 2 || day.len() != 2 {
        return None;
    }
    let (year, month, day): (i64, i64, i64) =
        (year.parse().ok()?, month.parse().ok()?, day.parse().ok()?);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let longest = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if day < 1 || day > longest {
        return None;
    }
    let shifted = if month <= 2 { year - 1 } else { year };
    let era = shifted.div_euclid(400);
    let year_of_era = shifted - era * 400;
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    Some(era * 146_097 + day_of_era - 719_468)
}

pub(crate) fn today() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| i64::try_from(elapsed.as_secs()).unwrap_or(0));
    let z = seconds.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_count_days_like_the_calendar() {
        assert_eq!(days("1970-01-01"), Some(0));
        assert_eq!(days("2000-03-01"), Some(11_017));
        assert_eq!(days("2024-02-29").map(|d| d + 1), days("2024-03-01"));
        assert_eq!(days("2023-02-29"), None);
        assert_eq!(days("2027-13-01"), None);
        assert_eq!(days("2027-1-01"), None);
        assert_eq!(days("soon"), None);
    }

    #[test]
    fn today_is_a_date() {
        let now = today();
        assert!(days(&now).is_some(), "{now}");
        assert!(now.starts_with("20"));
    }

    #[test]
    fn reads_entries_and_refuses_the_rest() {
        let text = "[[accept]]\nfile = \"a/package-lock.json\"\ncheck = \"source-moved\"\npackage = \"x\"\nafter = \"files.test\"\nreason = \"mirror\"\nuntil = \"2027-03-01\"\n";
        let list = parse(text).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].check, Check::SourceMoved);
        for bad in [
            "oops = 1\n",
            &text.replace("2027-03-01", "later"),
            &text.replace("source-moved", "nothing"),
            &text.replace("reason = \"mirror\"", "reason = \" \""),
            &format!("{text}extra = 1\n"),
            &text.replace("package = \"x\"\n", ""),
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
