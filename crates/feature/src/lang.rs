//! The app's words in the language the person chose, for what Windows shows itself and for what search must find.
//! The pages translate everything else with `ui/language.js`, from the same lists: messages, action labels, headings and
//! the grey words on the right of a row stay English here. Never pass on anything of the person's, such as a file name.
use std::{
    collections::HashMap,
    fmt::Display,
    sync::{
        atomic::{AtomicUsize, Ordering},
        OnceLock,
    },
};

/// English first. The others as Tinycast has them.
const LISTS: [(&str, &str); 9] = [
    ("en", ""),
    ("de", include_str!("../../../ui/lang/de.js")),
    ("es", include_str!("../../../ui/lang/es.js")),
    ("fr", include_str!("../../../ui/lang/fr.js")),
    ("ja", include_str!("../../../ui/lang/ja.js")),
    ("ko", include_str!("../../../ui/lang/ko.js")),
    ("pt", include_str!("../../../ui/lang/pt.js")),
    ("ru", include_str!("../../../ui/lang/ru.js")),
    ("zh-Hans", include_str!("../../../ui/lang/zh-Hans.js")),
];

/// Places in `LISTS`: the language in use, and the one Windows is in.
static NOW: AtomicUsize = AtomicUsize::new(0);
static SYSTEM: AtomicUsize = AtomicUsize::new(0);

/// `pt-PT` is Portuguese. A language without a list is English.
fn place(tag: &str) -> usize {
    let base = tag.split(['-', '_']).next().unwrap_or_default().to_lowercase();
    LISTS.iter().position(|(code, _)| code.split('-').next() == Some(&base)).unwrap_or(0)
}

/// What `system` stands for. Call it once at the start, before `set`.
pub fn set_system(tag: &str) {
    SYSTEM.store(place(tag), Ordering::SeqCst);
}

/// `system`, or a language such as `de`. True when that changes the language in use.
pub fn set(choice: &str) -> bool {
    let new = if choice == "system" { SYSTEM.load(Ordering::SeqCst) } else { place(choice) };
    NOW.swap(new, Ordering::SeqCst) != new
}

/// The language in use, such as `de` or `zh-Hans`.
pub fn code() -> &'static str {
    LISTS[NOW.load(Ordering::SeqCst)].0
}

/// Whether that is the language Windows is in.
pub fn is_system() -> bool {
    NOW.load(Ordering::SeqCst) == SYSTEM.load(Ordering::SeqCst)
}

/// Keys are kept with straight quotes.
fn plain(text: &str) -> String {
    text.replace(['’', '‘'], "'").replace('\u{a0}', " ")
}

fn read(list: &str) -> HashMap<String, String> {
    let body = list.find('{').zip(list.rfind('}')).map_or("", |(from, to)| &list[from..to]);
    serde_json::from_str(&format!("{}}}", body.trim_end().trim_end_matches(','))).unwrap_or_default()
}

fn words() -> &'static HashMap<String, String> {
    static READ: [OnceLock<HashMap<String, String>>; LISTS.len()] = [const { OnceLock::new() }; LISTS.len()];
    let now = NOW.load(Ordering::SeqCst);
    READ[now].get_or_init(|| read(LISTS[now].1))
}

/// The app's text in the language in use. Text without a translation stays English.
pub fn tr(text: &str) -> String {
    if NOW.load(Ordering::SeqCst) == 0 {
        return text.into();
    }
    words().get(&plain(text)).cloned().unwrap_or_else(|| text.into())
}

/// `{0}` stands for the first value. Use the macro [`tr!`](crate::tr!).
pub fn fill(text: &str, values: &[&dyn Display]) -> String {
    let text = tr(text);
    let mut out = String::new();
    let mut rest = text.as_str();
    while let Some(at) = rest.find('{') {
        let number = rest[at + 1..].find('}').and_then(|end| Some((rest[at + 1..at + 1 + end].parse::<usize>().ok()?, at + end + 2)));
        match number.and_then(|(n, end)| Some((values.get(n)?, end))) {
            Some((value, end)) => {
                out.push_str(&rest[..at]);
                out.push_str(&value.to_string());
                rest = &rest[end..];
            }
            None => {
                out.push_str(&rest[..=at]);
                rest = &rest[at + 1..];
            }
        }
    }
    out + rest
}

/// Months, weekdays from Monday, whole weekdays, and how a day is written: `{0}` the day, `{1}` the month's name, `{2}` its number.
/// Only for text made in Rust. The pages ask the browser. Wording from Unicode's CLDR.
type Names = (&'static str, &'static str, &'static str, &'static str);
#[rustfmt::skip]
const DATES: [Names; 9] = [
    ("Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec", "Mon Tue Wed Thu Fri Sat Sun", "Monday Tuesday Wednesday Thursday Friday Saturday Sunday", "{1} {0}"),
    ("Jan. Feb. März Apr. Mai Juni Juli Aug. Sept. Okt. Nov. Dez.", "Mo Di Mi Do Fr Sa So", "Montag Dienstag Mittwoch Donnerstag Freitag Samstag Sonntag", "{0}. {1}"),
    ("ene feb mar abr may jun jul ago sept oct nov dic", "lun mar mié jue vie sáb dom", "lunes martes miércoles jueves viernes sábado domingo", "{0} {1}"),
    ("janv. févr. mars avr. mai juin juil. août sept. oct. nov. déc.", "lun. mar. mer. jeu. ven. sam. dim.", "lundi mardi mercredi jeudi vendredi samedi dimanche", "{0} {1}"),
    ("", "月 火 水 木 金 土 日", "月曜日 火曜日 水曜日 木曜日 金曜日 土曜日 日曜日", "{2}月{0}日"),
    ("", "월 화 수 목 금 토 일", "월요일 화요일 수요일 목요일 금요일 토요일 일요일", "{2}월 {0}일"),
    ("jan. fev. mar. abr. mai. jun. jul. ago. set. out. nov. dez.", "seg. ter. qua. qui. sex. sáb. dom.", "segunda-feira terça-feira quarta-feira quinta-feira sexta-feira sábado domingo", "{0} de {1}"),
    ("янв. февр. мар. апр. мая июн. июл. авг. сент. окт. нояб. дек.", "пн вт ср чт пт сб вс", "понедельник вторник среда четверг пятница суббота воскресенье", "{0} {1}"),
    ("", "周一 周二 周三 周四 周五 周六 周日", "星期一 星期二 星期三 星期四 星期五 星期六 星期日", "{2}月{0}日"),
];

/// `Jan 5`, or `5. Jan.`. January is 1.
pub fn date(month: u32, day: u32) -> String {
    let (months, .., order) = DATES[NOW.load(Ordering::SeqCst)];
    let name = months.split(' ').nth(month as usize - 1).unwrap_or_default();
    order.replace("{0}", &day.to_string()).replace("{1}", name).replace("{2}", &month.to_string())
}

/// `Mon`, or `Monday` when `whole`. Monday is 0.
pub fn weekday(day: u32, whole: bool) -> &'static str {
    let (_, short, long, _) = DATES[NOW.load(Ordering::SeqCst)];
    if whole { long } else { short }.split(' ').nth(day as usize).unwrap_or_default()
}

/// `tr!("Settings")`, or with values, which stay as they are: `tr!("Welcome to {0}", name)`.
#[macro_export]
macro_rules! tr {
    ($text:literal) => { $crate::lang::tr($text) };
    ($text:literal, $($value:expr),+ $(,)?) => { $crate::lang::fill($text, &[$(&$value as &dyn ::std::fmt::Display),+]) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn slots(text: &str) -> BTreeSet<&str> {
        text.split('{').skip(1).filter_map(|p| p.split_once('}')).map(|(n, _)| n).filter(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit()).collect()
    }

    #[test]
    fn every_list_is_whole() {
        for (code, list) in &LISTS[1..] {
            let words = read(list);
            assert!(words.len() > 300, "{code}");
            for (key, text) in &words {
                assert_eq!(*key, plain(key));
                assert_eq!(slots(key), slots(text), "{code}: {key}");
                assert!(!text.trim().is_empty(), "{code}: {key}");
            }
        }
    }

    #[test]
    fn languages_are_found_by_their_tag() {
        for (tag, code) in [("pt-PT", "pt"), ("zh-CN", "zh-Hans"), ("de_AT", "de"), ("nl-NL", "en"), ("", "en"), ("EN", "en")] {
            assert_eq!(LISTS[place(tag)].0, code, "{tag}");
        }
    }

    #[test]
    fn dates_have_every_name() {
        for (months, short, long, order) in DATES {
            let count = |names: &str| names.split(' ').count();
            assert_eq!((count(short), count(long)), (7, 7), "{long}");
            assert!(count(months) == 12 || order.contains("{2}"), "{months}");
        }
        assert_eq!((date(1, 5).as_str(), weekday(6, true)), ("Jan 5", "Sunday"));
    }

    #[test]
    fn values_stay_as_they_are() {
        assert_eq!(tr!("Settings"), "Settings");
        assert_eq!(tr!("{1} of {0}: {x}", "{1}", 2), "2 of {1}: {x}");
    }
}
