//! Ported from Tinycast: CalculatorEngine/Phrases/{CalcScience,CalcPitch,CalcText}.swift and
//! Units/{CalcSubstance,CalcPixelDensity}.swift.

use super::format::{copy_text, display, grouped as separated};
use super::parser::{value, Kind, NO_RATES};
use super::phrases::{combined, phrase};
use super::token::{Op, Token};
use super::units::{self, Category};
use super::{quantity, Answer, CalcResult};
use std::collections::HashMap;
use std::sync::LazyLock;
use unicode_segmentation::UnicodeSegmentation;

/// Every word with a capital, the rest of it small.
fn capitalized(text: &str) -> String {
    let mut inside = false;
    let mut output = String::new();
    for c in text.chars() {
        if inside { output.extend(c.to_lowercase()) } else { output.extend(c.to_uppercase()) }
        inside = c.is_alphanumeric() || (inside && matches!(c, '\'' | '’'));
    }
    output
}

// ---- Constants and chemistry ----

const CONSTANTS: [(&str, &str); 24] = [
    ("speed of light", "299792458 m/s"), ("light speed", "299792458 m/s"), ("speed of sound", "343 m/s"),
    ("standard gravity", "9.80665 m/s2"), ("gravity", "9.80665 m/s2"),
    ("gravitational constant", "6.6743e-11 m³/(kg·s²)"), ("planck constant", "6.62607015e-34 J*s"),
    ("planck's constant", "6.62607015e-34 J*s"), ("boltzmann constant", "1.380649e-23 J/K"),
    ("avogadro constant", "6.02214076e23 /mol"), ("avogadro number", "6.02214076e23"),
    ("avogadro's number", "6.02214076e23"), ("gas constant", "8.314462618 J/(mol·K)"),
    ("elementary charge", "1.602176634e-19 coulomb"), ("electron mass", "9.1093837015e-31 kg"),
    ("proton mass", "1.67262192369e-27 kg"), ("neutron mass", "1.67492749804e-27 kg"),
    ("earth mass", "5.9722e24 kg"), ("mass of earth", "5.9722e24 kg"), ("earth radius", "6371 km"),
    ("radius of earth", "6371 km"), ("solar mass", "1.98847e30 kg"), ("mass of the sun", "1.98847e30 kg"),
    ("absolute zero", "-273.15 °C"),
];

/// `Some(None)` when a phrase is named but does not solve, so the calculator stops there.
pub fn evaluate(query: &str, solve: impl Fn(&str) -> Option<CalcResult>) -> Option<Option<CalcResult>> {
    // The same length as the query, so positions in one hold in the other.
    let lowered = query.to_ascii_lowercase();
    if let Some(mass) = molar_mass(query, &lowered) {
        return Some(mass);
    }
    for (name, literal) in CONSTANTS {
        let Some(start) = lowered.find(name) else { continue };
        let (before, after) = (&query[..start], &query[start + name.len()..]);
        if before.ends_with(char::is_alphabetic) || after.starts_with(char::is_alphabetic) {
            continue;
        }
        let badge = capitalized(name);
        let rest = format!("{before}{after}");
        if rest.trim().is_empty() || rest.trim().eq_ignore_ascii_case("the") {
            let digits = literal.split(' ').next().unwrap_or(literal);
            let unit = &literal[digits.len()..];
            let Ok(number) = digits.parse::<f64>() else { return Some(None) };
            let text = copy_text(number);
            let answer = Answer::Value { display: separated(&text) + unit, copy_text: text + unit };
            return Some(Some(CalcResult::new(query, answer).badges(&badge, "Value")));
        }
        return Some(
            solve(&format!("{before}{literal}{after}"))
                .filter(|solved| !solved.is_error() || !solved.rate_feeds.is_empty())
                .map(|solved| CalcResult { source_badge: Some(badge), ..solved }.echoing(query.to_owned())),
        );
    }
    None
}

fn molar_mass(query: &str, lowered: &str) -> Option<Option<CalcResult>> {
    let leads = ["molar mass of ", "molar mass ", "molecular weight of ", "molecular mass of "];
    let formula = match leads.iter().find(|lead| lowered.starts_with(**lead)) {
        Some(lead) => &query[lead.len()..],
        None => &query[..lowered.strip_suffix(" molar mass")?.len()],
    };
    let formula = formula.trim();
    if formula.is_empty() || formula.chars().count() > 64 || formula.starts_with("of") {
        return Some(None);
    }
    Some(mass(formula).map(|grams| {
        let answer = Answer::number((grams * 1000.0).round() / 1000.0, " g/mol");
        CalcResult::new(query, answer).badges(formula, "Molar Mass").unchained()
    }))
}

const WEIGHTS: &str = "H 1.008 He 4.0026 Li 6.94 Be 9.0122 B 10.81 C 12.011 N 14.007 O 15.999 F 18.998 Ne 20.18 \
    Na 22.99 Mg 24.305 Al 26.982 Si 28.085 P 30.974 S 32.06 Cl 35.45 Ar 39.95 K 39.098 Ca 40.078 \
    Sc 44.956 Ti 47.867 V 50.942 Cr 51.996 Mn 54.938 Fe 55.845 Co 58.933 Ni 58.693 Cu 63.546 \
    Zn 65.38 Ga 69.723 Ge 72.63 As 74.922 Se 78.971 Br 79.904 Kr 83.798 Rb 85.468 Sr 87.62 \
    Y 88.906 Zr 91.224 Nb 92.906 Mo 95.95 Tc 98 Ru 101.07 Rh 102.91 Pd 106.42 Ag 107.87 \
    Cd 112.41 In 114.82 Sn 118.71 Sb 121.76 Te 127.6 I 126.9 Xe 131.29 Cs 132.91 Ba 137.33 \
    La 138.91 Ce 140.12 Pr 140.91 Nd 144.24 Pm 145 Sm 150.36 Eu 151.96 Gd 157.25 Tb 158.93 \
    Dy 162.5 Ho 164.93 Er 167.26 Tm 168.93 Yb 173.05 Lu 174.97 Hf 178.49 Ta 180.95 W 183.84 \
    Re 186.21 Os 190.23 Ir 192.22 Pt 195.08 Au 196.97 Hg 200.59 Tl 204.38 Pb 207.2 Bi 208.98 \
    Po 209 At 210 Rn 222 Fr 223 Ra 226 Ac 227 Th 232.04 Pa 231.04 U 238.03 Np 237 Pu 244 \
    Am 243 Cm 247 Bk 247 Cf 251 Es 252 Fm 257 Md 258 No 259 Lr 266";

fn weight(symbol: &str) -> Option<f64> {
    let mut fields = WEIGHTS.split_whitespace();
    while let (Some(name), Some(weight)) = (fields.next(), fields.next()) {
        if name == symbol {
            return weight.parse().ok();
        }
    }
    None
}

fn mass(formula: &str) -> Option<f64> {
    // Lowercase needs a digit, or a word such as `water` would read as W·At·Er.
    let written = if formula.contains(char::is_uppercase) {
        formula.to_owned()
    } else {
        formula.contains(|c: char| c.is_ascii_digit()).then(|| cased(formula))??
    };
    let mut total = 0.0;
    for part in written.split(['·', '*', '•', '.']).filter(|p| !p.is_empty()) {
        let units = part.trim_start_matches(|c: char| c.is_ascii_digit());
        let count = &part[..part.len() - units.len()];
        let chars: Vec<char> = units.chars().collect();
        let mut index = 0;
        let mass = group(&chars, &mut index, 0).filter(|_| index == chars.len())?;
        total += mass * if count.is_empty() { 1.0 } else { count.parse().ok()? };
    }
    (total > 0.0).then_some(total)
}

fn group(chars: &[char], index: &mut usize, depth: u8) -> Option<f64> {
    if depth >= 8 {
        return None;
    }
    let mut total = 0.0;
    loop {
        let part = match chars.get(*index) {
            Some('(' | '[') => {
                *index += 1;
                let inner = group(chars, index, depth + 1)?;
                if !matches!(chars.get(*index), Some(')' | ']')) {
                    return None;
                }
                *index += 1;
                inner
            }
            Some(c) if c.is_uppercase() => {
                let mut symbol = c.to_string();
                *index += 1;
                if let Some(c) = chars.get(*index).filter(|c| c.is_lowercase()) {
                    symbol.push(*c);
                    *index += 1;
                }
                weight(&symbol)?
            }
            _ => return (total > 0.0).then_some(total),
        };
        let mut count = 0;
        while let Some(digit) = chars.get(*index).and_then(|c| c.to_digit(10)) {
            if count >= 100_000 {
                return None;
            }
            count = count * 10 + digit;
            *index += 1;
        }
        total += part * f64::from(count.max(1));
    }
}

/// `h2so4` as `H2SO4`. `co2` could be CO₂ or Co₂, so it stays silent rather than guessing.
fn cased(formula: &str) -> Option<String> {
    let mut output = String::new();
    let mut rest = formula;
    while !rest.is_empty() {
        let after = rest.trim_start_matches(char::is_alphabetic);
        if after.len() < rest.len() {
            output += &symbols(&rest[..rest.len() - after.len()])?;
        }
        let next = after.find(char::is_alphabetic).unwrap_or(after.len());
        output += &after[..next];
        rest = &after[next..];
    }
    Some(output)
}

/// A run of letters split into elements, when there is only one way to.
fn symbols(run: &str) -> Option<String> {
    let letters: Vec<char> = run.chars().collect();
    let mut readings: Vec<(u32, String)> = vec![(0, String::new()); letters.len()];
    readings.push((1, String::new()));
    for start in (0..letters.len()).rev() {
        for length in 1..=2.min(letters.len() - start) {
            let symbol = capitalized(&letters[start..start + length].iter().collect::<String>());
            let (ways, tail) = readings[start + length].clone();
            if ways > 0 && weight(&symbol).is_some() {
                readings[start] = ((readings[start].0 + ways).min(2), symbol + &tail);
            }
        }
    }
    let (ways, text) = readings.swap_remove(0);
    (ways == 1).then_some(text)
}

// ---- Musical pitch ----

/// Equal-tempered pitch against frequency, A4 at 440 Hz: `440 hz to pitch`, `c4 to hz`.
pub fn pitch(tokens: &[Token], query: &str) -> Option<CalcResult> {
    let [source @ .., connector, Token::Ident(target)] = tokens else { return None };
    if source.is_empty() || !connector.is_connector() {
        return None;
    }
    if target == "pitch" || target == "note" {
        let value = value(source)?;
        let Kind::Unit(unit) = value.kind else { return None };
        let hertz = value.amount * unit.factor;
        if unit.category != Category::Frequency || hertz <= 0.0 {
            return None;
        }
        let midi = (69.0 + 12.0 * (hertz / 440.0).log2()).round();
        if !(0.0..=127.0).contains(&midi) {
            return None;
        }
        let names = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
        let midi = midi as usize;
        let text = format!("{}{}", names[midi % 12], (midi / 12) as i32 - 1);
        return Some(phrase(query, Answer::text(&text), "Pitch").unchained());
    }
    let [Token::Ident(name)] = source else { return None };
    let midi = midi_number(name)?;
    let unit = units::get(target).filter(|u| u.category == Category::Frequency)?;
    let hertz = 440.0 * ((midi - 69.0) / 12.0).exp2();
    Some(phrase(query, Answer::measurement(hertz / unit.factor, unit), &unit.name))
}

/// `a4`, `c-1`, `bb3`: a natural or flat note and its octave, as the MIDI number it names.
fn midi_number(name: &str) -> Option<f64> {
    let name = name.to_lowercase();
    let mut chars = name.chars();
    let step = match chars.next()? {
        'c' => 0,
        'd' => 2,
        'e' => 4,
        'f' => 5,
        'g' => 7,
        'a' => 9,
        'b' => 11,
        _ => return None,
    };
    let rest = chars.as_str();
    let (flat, octave) = match rest.strip_prefix('b') {
        Some(octave) if !octave.is_empty() => (1, octave),
        _ => (0, rest),
    };
    let octave: i32 = octave.parse().ok().filter(|o| (-1..=9).contains(o))?;
    let midi = (octave + 1) * 12 + step - flat;
    (0..=127).contains(&midi).then(|| midi.into())
}

// ---- Quoted text ----

fn is_quote(c: char) -> bool {
    matches!(c, '"' | '“' | '”')
}

/// `length of "hello"`, `"hello" in uppercase`, `last 2 words of "one two three"`.
pub fn quoted(query: &str) -> Option<CalcResult> {
    let (open, mark) = query.char_indices().find(|(_, c)| is_quote(*c))?;
    let close = query.rfind(is_quote).filter(|close| *close > open)?;
    let text = &query[open + mark.len_utf8()..close];
    let split = |text: &str| text.to_lowercase().split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    let mut words = split(&query[..open]);
    let after = split(query[close..].trim_start_matches(is_quote));
    if words.last().is_some_and(|w| w == "of" || w == "in") {
        words.pop();
    }
    match after.split_first() {
        Some((lead, rest)) if words.is_empty() && matches!(lead.as_str(), "to" | "in" | "as") => {
            words = rest.to_vec();
        }
        Some(_) => return None,
        None => {}
    }
    let card = |answer, badge| CalcResult::new(query, answer).badges("Text", badge);
    let count = |count: usize, badge| Some(card(Answer::number(count as f64, ""), badge));
    let parts = || text.split_whitespace();
    let output = match words.join(" ").as_str() {
        "length" | "len" | "count" | "character count" | "characters" | "chars" | "letters"
        | "count characters" => return count(text.graphemes(true).count(), "Characters"),
        "word count" | "words" | "count words" => return count(parts().count(), "Words"),
        "uppercase" | "upper case" | "upper" | "caps" => text.to_uppercase(),
        "lowercase" | "lower case" | "lower" => text.to_lowercase(),
        "capitalize" | "capitalized" | "title case" => capitalized(text),
        "reverse" | "reversed" => text.graphemes(true).rev().collect(),
        "trim" | "trimmed" => text.trim().to_owned(),
        _ => {
            let [end, number, unit] = &words[..] else { return None };
            let first = end == "first";
            if !first && end != "last" {
                return None;
            }
            let number: usize = number.parse().ok()?;
            let (all, joiner): (Vec<&str>, _) = match unit.as_str() {
                "characters" | "character" | "chars" | "char" | "letters" => (text.graphemes(true).collect(), ""),
                "words" | "word" => (parts().collect(), " "),
                _ => return None,
            };
            let number = number.min(all.len());
            let taken = if first { &all[..number] } else { &all[all.len() - number..] };
            taken.join(joiner)
        }
    };
    (!output.is_empty()).then(|| card(Answer::text(&output), "Result").unchained())
}

// ---- Cooking ----

/// Grams per US cup, from USDA FoodData Central's household measures.
const GRAMS_PER_CUP: &str = "water 236.5882365|milk 244|buttermilk 245|heavy cream 238|cream 238|sour cream 230\
    |yogurt 245|yoghurt 245|cream cheese 232|flour 125|all purpose flour 125|bread flour 137\
    |whole wheat flour 120|sugar 200|granulated sugar 200|white sugar 200|brown sugar 220\
    |powdered sugar 120|icing sugar 120|butter 227|honey 339|maple syrup 315|molasses 337|corn syrup 328\
    |oil 218|vegetable oil 218|olive oil 216|coconut oil 218|shortening 205|lard 205|salt 292\
    |baking soda 220.8|baking powder 220.8|cocoa 86|cocoa powder 86|cornstarch 128|oats 81|rolled oats 81\
    |rice 185|white rice 185|brown rice 190|quinoa 170|lentils 192|peanut butter 258|chocolate chips 168\
    |raisins 145|almonds 143|walnuts 117|shredded cheese 113|parmesan 100|mayonnaise 220|ketchup 240";

static INGREDIENTS: LazyLock<HashMap<&str, f64>> = LazyLock::new(|| {
    let entry = |line: &'static str| line.rsplit_once(' ').and_then(|(name, g)| Some((name, g.parse().ok()?)));
    GRAMS_PER_CUP.split('|').filter_map(entry).collect()
});

const CUP_MILLILITERS: f64 = 236.588_236_5;

/// The ingredient that `tokens` ends with, longest name first, and what comes before it.
fn ingredient(tokens: &[Token]) -> Option<(&[Token], &'static str, f64)> {
    (1..=tokens.len().min(3)).rev().find_map(|length| {
        let (rest, name) = tokens.split_at(tokens.len() - length);
        let name = name.iter().map(Token::ident).collect::<Option<Vec<_>>>()?.join(" ");
        INGREDIENTS.get_key_value(name.as_str()).map(|(name, grams)| (rest, *name, *grams / CUP_MILLILITERS))
    })
}

/// Between weight and volume: `1 cup of flour in grams`, `density of honey`.
pub fn cooking(tokens: &[Token], query: &str) -> Option<CalcResult> {
    let named = match tokens {
        [first, of, rest @ ..] if first.is_word("density") && of.is_word("of") => ingredient(rest),
        [rest @ .., last] if last.is_word("density") => ingredient(rest),
        _ => None,
    };
    if let Some(([], name, density)) = named {
        let answer = Answer::text(&format!("{} g/cm³", display(density)));
        return Some(CalcResult::new(query, answer).badges(&capitalized(name), "Density").unchained());
    }
    let [source @ .., connector, Token::Ident(target)] = tokens else { return None };
    if !connector.is_connector() {
        return None;
    }
    let target = units::get(target).or_else(|| units::get(&target.to_lowercase()))?;
    let (amount, name, density) = ingredient(source)?;
    let amount = value(amount.strip_suffix(&[Token::word("of")]).unwrap_or(amount))?;
    let Kind::Unit(unit) = amount.kind else { return None };
    let output = match (unit.category, target.category) {
        (Category::Volume, Category::Weight) => {
            amount.amount * unit.factor * 1e6 * density / 1000.0 / target.factor
        }
        (Category::Weight, Category::Volume) => {
            amount.amount * unit.factor * 1000.0 / density / 1e6 / target.factor
        }
        (Category::Volume, Category::Volume) | (Category::Weight, Category::Weight) => {
            units::convert(amount.amount, &unit, target)
        }
        _ => return None,
    };
    let expression = format!("{} {} {name}", display(amount.amount), unit.symbol);
    output.is_finite().then(|| {
        CalcResult::new(&expression, Answer::measurement(output, target)).badges(&capitalized(name), &target.name)
    })
}

// ---- Screens ----

/// Pixels against physical size: `3000 px to inches at 300 ppi`, `ppi of 27 inch display at 3840x2160`.
pub fn pixel_density(tokens: &[Token], query: &str) -> Option<CalcResult> {
    let at = tokens.iter().rposition(|t| t.is_word("at") || t.is_word("with"))?;
    let (before, after) = (&tokens[..at], &tokens[at + 1..]);
    resized(before, after, query).or_else(|| display_density(before, after, query))
}

/// Pixels divide by the density, and lengths multiply by it.
fn resized(before: &[Token], density: &[Token], query: &str) -> Option<CalcResult> {
    let [source @ .., connector, Token::Ident(_)] = before else { return None };
    let category = |tokens: &[Token]| match value(tokens)?.kind {
        Kind::Unit(unit) => Some(unit.category),
        _ => None,
    };
    if source.is_empty() || !connector.is_connector() || category(density)? != Category::PixelDensity {
        return None;
    }
    let op = match category(source)? {
        Category::Pixels => Op::Divide,
        Category::Length => Op::Multiply,
        _ => return None,
    };
    let expression = [&combined(source, op, density), &before[source.len()..]].concat();
    quantity::evaluate(&expression, query, &NO_RATES, None, false)
}

fn display_density(before: &[Token], after: &[Token], query: &str) -> Option<CalcResult> {
    let [ask, of, size @ ..] = before else { return None };
    let [width, by, height] = after else { return None };
    if !(ask.is_word("ppi") || ask.is_word("density"))
        || !of.is_word("of")
        || !(by.is_word("x") || *by == Token::Op(Op::Multiply))
    {
        return None;
    }
    let size = match size {
        [rest @ .., last] if matches!(last.ident(), Some("display" | "screen" | "monitor" | "device")) => rest,
        size => size,
    };
    let diagonal = value(size)?;
    let inches = match diagonal.kind {
        Kind::Scalar => diagonal.amount,
        Kind::Unit(unit) if unit.category == Category::Length => {
            diagonal.amount * unit.factor / units::get("in")?.factor
        }
        _ => return None,
    };
    let density = width.number()?.hypot(height.number()?) / inches;
    let ppi = units::get("ppi")?;
    (inches > 0.0 && density.is_finite())
        .then(|| phrase(query, Answer::measurement(density, ppi), &ppi.name))
}
