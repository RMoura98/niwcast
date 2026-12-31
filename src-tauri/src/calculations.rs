//! The calculator's card and its history page.
//! Ported from Tinycast (AGPL-3.0): Tinycast/Features/Calculator/{CalculatorCardView,CalculatorHistoryScreen}.swift.
use crate::clips::bucket;
use chrono::{DateTime, Datelike, Local, NaiveDate};
use niwcast_core::{
    calc::{Answer, CalcResult, Feed, RateStatus},
    lists::Calculation,
};
use niwcast_feature::{lang, tr, Action, Row};

fn local(at: f64) -> Option<DateTime<Local>> {
    DateTime::from_timestamp(at as i64, 0).map(|d| d.with_timezone(&Local))
}

fn moment(at: f64, hour24: bool) -> String {
    let time = if hour24 { "%H:%M" } else { "%-I:%M %p" };
    local(at).map(|d| format!("{}, {}", lang::date(d.month(), d.day()), d.format(time))).unwrap_or_default()
}

/// `status` is set when the answer used exchange rates.
pub fn card(result: CalcResult, status: Option<RateStatus>, hour24: bool) -> Row {
    let feeds = &result.rate_feeds;
    let mut section = vec![tr!("Calculator")];
    let waiting = match status {
        None | Some(RateStatus::Updated { .. } | RateStatus::Saved { .. }) => None,
        Some(RateStatus::Loading) => Some("Getting exchange rates…"),
        Some(RateStatus::Unavailable) if feeds.contains(&Feed::Crypto) => Some("Crypto prices aren't available yet."),
        Some(RateStatus::Unavailable) => Some("Couldn't get exchange rates. Trying again soon."),
    };
    section.extend(match status {
        Some(RateStatus::Updated { at }) => Some(tr!("Updated {0}", moment(at, hour24))),
        Some(RateStatus::Saved { at }) => Some(tr!("Using rates from {0}", moment(at, hour24))),
        _ => None,
    });
    // Named wherever the rates are used: both sources ask for it.
    section.extend(feeds.iter().map(|f| lang::tr(f.credit())));

    let refresh = (status.is_some() && status != Some(RateStatus::Loading))
        .then(|| Action::new("refresh-rates", "Refresh Exchange Rates", ""));
    let badges = [result.source_badge, result.target_badge];
    let badges = if badges.iter().any(Option::is_some) { badges.map(Option::unwrap_or_default).to_vec() } else { vec![] };
    let row = Row { subtitle: result.expression, section: section.join(" · "), symbol: "calculator".into(), badges, ..Row::default() };
    match result.answer {
        Answer::Value { display, copy_text } => {
            let chain = result.can_chain.then(|| Action::new("put-answer", "Put Answer in Search Bar", "Ctrl+Enter"));
            let actions = [
                Some(Action::new("copy", "Copy Answer", "Enter")),
                chain,
                Some(Action::new("copy-calculation", "Copy Calculation", "Ctrl+Shift+Enter")),
                refresh,
            ];
            Row { id: format!("calc:{copy_text}"), title: display, actions: actions.into_iter().flatten().collect(), ..row }
        }
        Answer::Error { message } => Row {
            id: "calc-error:".into(),
            title: lang::tr(waiting.unwrap_or(&message)),
            actions: refresh.into_iter().collect(),
            ..row
        },
    }
}

/// `10 km = 6.21 mi`.
pub fn whole(entry: &Calculation) -> String {
    format!("{} = {}", entry.expression, entry.copy_text)
}

pub fn row(entry: &Calculation, today: NaiveDate) -> Row {
    Row {
        id: format!("past:{}", entry.id),
        title: entry.expression.clone(),
        accessory: entry.result.clone(),
        section: local(entry.created_at).map_or("Earlier", |d| bucket(d.date_naive(), today)).into(),
        symbol: "calculator".into(),
        actions: vec![
            Action::new("copy", "Copy Answer", "Enter"),
            Action::new("expression", "Copy Expression", "Ctrl+Enter"),
            Action::new("delete", "Delete Entry", "Ctrl+X"),
            Action::new("delete-all", "Delete All Entries", "Ctrl+Shift+X"),
        ],
        ..Row::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use niwcast_core::calc::{calculate, Settings};

    fn ids(row: &Row) -> Vec<&str> {
        row.actions.iter().map(|a| a.id.as_str()).collect()
    }

    #[test]
    fn an_answer_offers_what_it_can() {
        let sum = card(calculate("2+3", &Settings::default(), 0.0).unwrap(), None, true);
        assert_eq!((sum.id.as_str(), sum.section.as_str()), ("calc:5", "Calculator"));
        assert_eq!(ids(&sum), ["copy", "put-answer", "copy-calculation"]);
    }

    #[test]
    fn rates_say_how_old_they_are() {
        let ask = || calculate("10 usd to eur", &Settings::default(), 0.0).unwrap();
        let old = card(ask(), Some(RateStatus::Saved { at: 0.0 }), true);
        assert!(old.section.starts_with("Calculator · Using rates from "), "{}", old.section);
        assert_eq!(ids(&old), ["refresh-rates"]);
        let loading = card(ask(), Some(RateStatus::Loading), true);
        assert!(loading.actions.is_empty() && loading.title == "Getting exchange rates…");
    }

    #[test]
    fn a_past_calculation_shows_both_sides() {
        let entry = Calculation { id: 7, expression: "2 + 3".into(), result: "5".into(), copy_text: "5".into(), created_at: 0.0 };
        assert_eq!(whole(&entry), "2 + 3 = 5");
        let shown = row(&entry, Local::now().date_naive());
        assert_eq!((shown.id.as_str(), shown.accessory.as_str(), shown.section.as_str()), ("past:7", "5", "Earlier"));
    }
}
