//! Ported from Tinycast: CalculatorEngine/Units/{UnitDef,UnitCategory,CalcDimension,CalcUnitCatalog,
//! CalcUnits,CalcUnitExpression,CalcMixedUnits}.swift. The unit table is `data/units.txt`.

use super::currency::{self, Currency};
use super::format::{copy_text, display};
use super::parser;
use super::token::{Op, Token};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

/// Powers of length, mass, time, data, electric current, pixels, currency and substance.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Dimension([f64; 8]);

pub const SCALAR: Dimension = Dimension([0.0; 8]);
pub const MONEY: Dimension = Dimension([0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
const TIME: Dimension = Dimension([0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0]);

impl Dimension {
    pub fn adding(self, other: Self, scale: f64) -> Self {
        Self(std::array::from_fn(|i| self.0[i] + other.0[i] * scale))
    }

    pub fn raised(self, power: f64) -> Self {
        // Adding zero turns -0 into 0.
        Self(self.0.map(|v| v * power + 0.0))
    }

    pub fn currency(self) -> f64 {
        self.0[6]
    }

    pub fn time(self) -> f64 {
        self.0[2]
    }
}

macro_rules! categories {
    ($($name:ident $key:literal $label:literal $dimension:expr;)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Category { $($name,)* Compound }

        impl Category {
            fn from_key(key: &str) -> Option<Self> {
                match key { $($key => Some(Self::$name),)* _ => None }
            }

            pub fn label(self) -> &'static str {
                match self { $(Self::$name => $label,)* Self::Compound => "Compound Units" }
            }

            fn dimension(self) -> Option<Dimension> {
                match self { $(Self::$name => dimension($dimension),)* Self::Compound => None }
            }
        }
    };
}

/// Length, mass, time, data, current, pixels, substance.
fn dimension(d: Option<[i8; 7]>) -> Option<Dimension> {
    let [l, m, t, d, a, p, s] = d?;
    Some(Dimension([l.into(), m.into(), t.into(), d.into(), a.into(), p.into(), 0.0, s.into()]))
}

categories! {
    Length "length" "Length" Some([1, 0, 0, 0, 0, 0, 0]);
    Weight "weight" "Weight" Some([0, 1, 0, 0, 0, 0, 0]);
    Temperature "temperature" "Temperature" None;
    Time "time" "Time" Some([0, 0, 1, 0, 0, 0, 0]);
    Area "area" "Area" Some([2, 0, 0, 0, 0, 0, 0]);
    Volume "volume" "Volume" Some([3, 0, 0, 0, 0, 0, 0]);
    DigitalStorage "digitalStorage" "Digital Storage" Some([0, 0, 0, 1, 0, 0, 0]);
    Angle "angle" "Angle" None;
    Speed "speed" "Speed" Some([1, 0, -1, 0, 0, 0, 0]);
    Pressure "pressure" "Pressure" Some([-1, 1, -2, 0, 0, 0, 0]);
    DataRate "dataRate" "Data Transfer Rate" Some([0, 0, -1, 1, 0, 0, 0]);
    Acceleration "acceleration" "Acceleration" Some([1, 0, -2, 0, 0, 0, 0]);
    Force "force" "Force" Some([1, 1, -2, 0, 0, 0, 0]);
    Energy "energy" "Energy" Some([2, 1, -2, 0, 0, 0, 0]);
    Power "power" "Power" Some([2, 1, -3, 0, 0, 0, 0]);
    Frequency "frequency" "Frequency" Some([0, 0, -1, 0, 0, 0, 0]);
    ElectricCurrent "electricCurrent" "Electric Current" Some([0, 0, 0, 0, 1, 0, 0]);
    Voltage "voltage" "Voltage" Some([2, 1, -3, 0, -1, 0, 0]);
    Resistance "resistance" "Resistance" Some([2, 1, -3, 0, -2, 0, 0]);
    ElectricCharge "electricCharge" "Electric Charge" Some([0, 0, 1, 0, 1, 0, 0]);
    VolumeFlow "volumeFlow" "Volume Flow Rate" Some([3, 0, -1, 0, 0, 0, 0]);
    Capacitance "capacitance" "Capacitance" Some([-2, -1, 4, 0, 2, 0, 0]);
    Inductance "inductance" "Inductance" Some([2, 1, -2, 0, -2, 0, 0]);
    Conductance "conductance" "Conductance" Some([-2, -1, 3, 0, 2, 0, 0]);
    MagneticFlux "magneticFlux" "Magnetic Flux" Some([2, 1, -2, 0, -1, 0, 0]);
    MagneticFluxDensity "magneticFluxDensity" "Magnetic Flux Density" Some([0, 1, -2, 0, -1, 0, 0]);
    Torque "torque" "Torque" Some([2, 1, -2, 0, 0, 0, 0]);
    Substance "substance" "Amount of Substance" Some([0, 0, 0, 0, 0, 0, 1]);
    FuelEconomy "fuelEconomy" "Fuel Economy" Some([-2, 0, 0, 0, 0, 0, 0]);
    FuelConsumption "fuelConsumption" "Fuel Consumption" Some([2, 0, 0, 0, 0, 0, 0]);
    Pixels "pixels" "Pixels" Some([0, 0, 0, 0, 0, 1, 0]);
    PixelArea "pixelArea" "Pixel Area" Some([0, 0, 0, 0, 0, 2, 0]);
    PixelDensity "pixelDensity" "Pixel Density" Some([-1, 0, 0, 0, 0, 1, 0]);
}

/// A unit as a map onto its base: `base = value * factor + offset`. Only temperature has an offset.
#[derive(Debug, Clone, PartialEq)]
pub struct Unit {
    pub symbol: String,
    pub name: String,
    pub category: Category,
    pub factor: f64,
    pub offset: f64,
    derived: Option<Dimension>,
    pub currency: Option<Arc<Currency>>,
}

pub type UnitRef = Arc<Unit>;

impl Unit {
    fn new(symbol: &str, name: &str, category: Category, factor: f64) -> Self {
        Self {
            symbol: symbol.to_owned(),
            name: name.to_owned(),
            category,
            factor,
            offset: 0.0,
            derived: None,
            currency: None,
        }
    }

    pub fn compound(symbol: String, factor: f64, dimension: Dimension, currency: Option<Arc<Currency>>) -> UnitRef {
        let currency = currency.filter(|_| dimension.currency() != 0.0);
        Arc::new(Self {
            derived: Some(dimension),
            currency,
            ..Self::new(&symbol, "Compound Units", Category::Compound, factor)
        })
    }

    pub fn dimension(&self) -> Option<Dimension> {
        self.derived.or_else(|| self.category.dimension())
    }

    pub fn is_compatible(&self, other: &Self) -> bool {
        (self.category != Category::Compound && self.category == other.category)
            || self.dimension().is_some_and(|d| Some(d) == other.dimension())
    }
}

pub fn get(name: &str) -> Option<&'static UnitRef> {
    CATALOG.get(name)
}

static CATALOG: LazyLock<HashMap<String, UnitRef>> = LazyLock::new(catalog);

fn catalog() -> HashMap<String, UnitRef> {
    let mut table: HashMap<String, UnitRef> = HashMap::new();
    let mut category = Category::Length;
    for line in include_str!("../../data/units.txt").lines() {
        let fields: Vec<&str> = line.split('|').collect();
        if let [key] = fields[..] {
            category = Category::from_key(key).unwrap_or(category);
            continue;
        }
        let [symbol, name, factor, aliases, ref rest @ ..] = fields[..] else { continue };
        let Ok(factor) = factor.parse() else { continue };
        let offset = rest.first().and_then(|o| o.parse().ok()).unwrap_or(0.0);
        let unit = Arc::new(Unit { offset, ..Unit::new(symbol, name, category, factor) });
        table.extend(aliases.split(',').map(|alias| (alias.to_owned(), unit.clone())));
    }

    for (prefix, name, factor) in [
        ("p", "Pico", 1e-12), ("n", "Nano", 1e-9), ("µ", "Micro", 1e-6), ("m", "Milli", 1e-3),
        ("c", "Centi", 1e-2), ("d", "Deci", 1e-1), ("k", "Kilo", 1e3), ("M", "Mega", 1e6),
        ("G", "Giga", 1e9), ("T", "Tera", 1e12), ("P", "Peta", 1e15),
    ] {
        for key in ["m", "g", "s", "hz", "n", "j", "w", "pa"] {
            let Some(base) = table.get(key).cloned() else { continue };
            let symbol = format!("{prefix}{}", base.symbol);
            let label = format!("{name}{}", base.name.to_lowercase());
            let unit = Arc::new(Unit::new(&symbol, &label, base.category, base.factor * factor));
            let noun = label.to_lowercase();
            let singular = noun.strip_suffix('s').unwrap_or(&noun).to_owned();
            let mut aliases = vec![symbol, noun, singular];
            if prefix == "µ" {
                aliases.extend(["u", "μ"].map(|p| format!("{p}{}", base.symbol)));
            }
            for alias in aliases {
                table.entry(alias).or_insert_with(|| unit.clone());
            }
        }
    }

    for (prefix, label, factor) in [
        ("", "", 1.0), ("k", "Kilo", 1e3), ("M", "Mega", 1e6), ("G", "Giga", 1e9), ("T", "Tera", 1e12),
        ("Ki", "Kibi", 1024.0), ("Mi", "Mebi", 1048576.0), ("Gi", "Gibi", 1073741824.0),
        ("Ti", "Tebi", 1099511627776.0),
    ] {
        let mut add = |symbol: String, name: String, category, factor| {
            table.insert(symbol.clone(), Arc::new(Unit::new(&symbol, &name, category, factor)));
        };
        let bytes = if label.is_empty() { "Bytes".to_owned() } else { format!("{label}bytes") };
        add(format!("{prefix}B/s"), format!("{bytes} per Second"), Category::DataRate, factor);
        if !prefix.is_empty() {
            add(format!("{prefix}bit"), format!("{label}bits"), Category::DigitalStorage, factor / 8.0);
            add(format!("{prefix}bit/s"), format!("{label}bits per Second"), Category::DataRate, factor / 8.0);
        }
    }
    table
}

/// The unit an answer of this dimension is given in when nothing better is known.
pub fn base(dimension: Dimension) -> Option<&'static UnitRef> {
    // Later names win where two share a dimension, as they do in Tinycast.
    [
        "m", "kg", "s", "m2", "m3", "b", "m/s", "pa", "bps", "m/s2", "n", "j", "w", "hz", "a", "v", "ohm",
        "as", "m3/s", "px", "px2", "ppi", "farad", "henry", "siemens", "wb", "tesla", "mol",
    ]
    .iter()
    .rev()
    .filter_map(|name| get(name))
    .find(|unit| unit.category.dimension() == Some(dimension))
}

pub fn product(lhs: &UnitRef, rhs: &UnitRef) -> Option<&'static UnitRef> {
    let (measure, duration) = if lhs.category == Category::Time { (rhs, lhs) } else { (lhs, rhs) };
    if duration.category != Category::Time {
        return None;
    }
    if let Some(accrued) = accrued(measure) {
        return Some(accrued);
    }
    if duration.factor < 60.0 {
        return None;
    }
    match measure.category {
        Category::Power => get(if measure.factor >= 1000.0 { "kwh" } else { "wh" }),
        Category::ElectricCurrent => get(if measure.factor <= 0.001 { "mah" } else { "ah" }),
        _ => None,
    }
}

/// A rate over time accrues in its own numerator, so `60 mph * 2 h` is miles rather than meters.
fn accrued(rate: &Unit) -> Option<&'static UnitRef> {
    let symbol = rate.symbol.replace('²', "2").replace('³', "3");
    let numerator = match symbol.as_str() {
        "mph" => "mi",
        "kn" => "nmi",
        other => other.split('/').next().filter(|n| *n != other)?,
    };
    let unit = get(numerator).or_else(|| get(&numerator.to_lowercase()))?;
    (unit.dimension()? == rate.dimension()?.adding(TIME, 1.0)).then_some(unit)
}

pub fn convert(amount: f64, from: &Unit, to: &Unit) -> f64 {
    (amount * from.factor + from.offset - to.offset) / to.factor
}

// ---- Conversions with a plain number on the left ----

pub enum Conversion {
    Value { input: f64, from: UnitRef, to: UnitRef, output: f64 },
    Mismatch { from: UnitRef, to: UnitRef },
}

/// `expr unit (to|in|->) unit`. Matching the last position lets "in" double as inches.
pub fn parse_conversion(tokens: &[Token]) -> Option<Conversion> {
    let [value @ .., from, connector, to] = tokens else { return None };
    if !connector.is_connector() {
        return None;
    }
    let (to, from) = (get(to.ident()?)?.clone(), get(from.ident()?)?.clone());
    let input = if value.is_empty() { 1.0 } else { parser::scalar(value)? };
    let output = if from.category != to.category && is_reciprocal(&from, &to, false) {
        reciprocal(input, &from, &to)?
    } else if let Some(output) = arc(input, &from, &to) {
        output
    } else if from.category != to.category {
        return Some(Conversion::Mismatch { from, to });
    } else {
        convert(input, &from, &to)
    };
    output.is_finite().then_some(Conversion::Value { input, from, to, output })
}

/// `day s` is `1 day` in `s`. Same category only, so two-word searches don't produce a card.
pub fn parse_pair(tokens: &[Token]) -> Option<Conversion> {
    let [from, to] = tokens else { return None };
    let (from, to) = (get(from.ident()?)?.clone(), get(to.ident()?)?.clone());
    if from.category != to.category {
        return None;
    }
    let output = convert(1.0, &from, &to);
    output.is_finite().then_some(Conversion::Value { input: 1.0, from, to, output })
}

const SPEED: Dimension = Dimension([1.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
const PACE: Dimension = Dimension([-1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0]);

/// `30 mpg to l/100km`, `10 km/h to min/km`; area shares fuel's dimension, so fuel goes by name.
pub fn is_reciprocal(from: &Unit, to: &Unit, fuel_ratio: bool) -> bool {
    let (Some(lhs), Some(rhs)) = (from.dimension(), to.dimension()) else { return false };
    let is_fuel = |unit: &Unit| matches!(unit.category, Category::FuelEconomy | Category::FuelConsumption);
    if is_fuel(to) && (is_fuel(from) || fuel_ratio) {
        return lhs.adding(rhs, 1.0) == SCALAR;
    }
    (lhs == SPEED && rhs == PACE) || (lhs == PACE && rhs == SPEED)
}

pub fn reciprocal(amount: f64, from: &Unit, to: &Unit) -> Option<f64> {
    let base = amount * from.factor;
    let output = 1.0 / base / to.factor;
    (base != 0.0 && output.is_finite()).then_some(output)
}

/// A nautical mile is an arcminute of latitude: `4° in nmi`.
pub fn arc(amount: f64, from: &Unit, to: &Unit) -> Option<f64> {
    let meters_per_radian = 1852.0 * 10800.0 / std::f64::consts::PI;
    if from.category == Category::Angle && to.symbol == "nmi" {
        return Some(amount * from.factor * meters_per_radian / to.factor);
    }
    (from.symbol == "nmi" && to.category == Category::Angle)
        .then(|| amount * from.factor / meters_per_radian / to.factor)
}

/// A conversion with no target named; `feet_and_inches` asks for both.
pub struct BareConversion {
    pub input: f64,
    pub from: UnitRef,
    pub to: UnitRef,
    pub output: f64,
    pub feet_and_inches: bool,
}

/// Symbol to counterpart, from `data/auto-targets.txt`.
static AUTO_TARGETS: LazyLock<HashMap<&str, (&str, bool)>> = LazyLock::new(|| {
    include_str!("../../data/auto-targets.txt")
        .lines()
        .filter_map(|line| {
            let mut fields = line.split('|');
            Some((fields.next()?, (fields.next()?, fields.next()? == "true")))
        })
        .collect()
});

/// `expr unit` with no connector. A spaced `k` is excluded, so `5 k` stays an app search.
pub fn parse_bare(tokens: &[Token]) -> Option<BareConversion> {
    let (last, value) = tokens.split_last()?;
    let name = last.ident().filter(|n| *n != "k")?;
    let from = get(name)?.clone();
    let (target, feet_and_inches) = *AUTO_TARGETS.get(from.symbol.as_str())?;
    let to = get(target)?.clone();
    let input = parser::scalar(value)?;
    let output = convert(input, &from, &to);
    output.is_finite().then_some(BareConversion { input, from, to, output, feet_and_inches })
}

// ---- Compound units such as `kg*m/s^2` ----

/// A unit by name, with a currency standing in as one.
pub fn named(name: &str) -> Option<UnitRef> {
    if let Some(unit) = get(name) {
        return Some(unit.clone());
    }
    let currency = currency::get(name)?;
    Some(Arc::new(Unit {
        derived: Some(MONEY),
        currency: Some(currency.clone()),
        ..Unit::new(&currency.code, &currency.name, Category::Compound, 1.0)
    }))
}

pub fn parse_expression(tokens: &[Token]) -> Option<UnitRef> {
    expression_prefix(tokens, 0).filter(|(_, end)| *end == tokens.len()).map(|(unit, _)| unit)
}

pub fn expression_prefix(tokens: &[Token], start: usize) -> Option<(UnitRef, usize)> {
    let (mut left, mut end) = factor(tokens, start)?;
    while let Some(Token::Op(op @ (Op::Multiply | Op::Divide))) = tokens.get(end) {
        let Some((right, next)) = factor(tokens, end + 1) else { break };
        let Some(combined) = combine(&left, &right, *op == Op::Divide) else { break };
        (left, end) = (combined, next);
    }
    Some((left, end))
}

pub fn factor(tokens: &[Token], start: usize) -> Option<(UnitRef, usize)> {
    let (unit, mut end) = match tokens.get(start)? {
        Token::Ident(name) => (named(name)?, start + 1),
        Token::Op(Op::Open) => {
            let (unit, end) = expression_prefix(tokens, start + 1)?;
            if tokens.get(end) != Some(&Token::Op(Op::Close)) {
                return None;
            }
            (unit, end + 1)
        }
        _ => return None,
    };
    if tokens.get(end) != Some(&Token::Op(Op::Power)) {
        return Some((unit, end));
    }
    end += 1;
    let negative = tokens.get(end) == Some(&Token::Op(Op::Subtract));
    end += usize::from(negative);
    let Some(Token::Number(number)) = tokens.get(end).filter(|t| t.number().is_some_and(|n| n <= 16.0)) else {
        return None;
    };
    Some((power(&unit, if negative { -number } else { *number })?, end + 1))
}

pub fn combine(left: &UnitRef, right: &UnitRef, dividing: bool) -> Option<UnitRef> {
    if left.currency.is_some() && right.currency.is_some() && left.currency != right.currency {
        return None;
    }
    let dimension = left.dimension()?.adding(right.dimension()?, if dividing { -1.0 } else { 1.0 });
    let factor = if dividing { left.factor / right.factor } else { left.factor * right.factor };
    if dimension.currency().abs() > 1.0 || !factor.is_finite() || factor <= 0.0 {
        return None;
    }
    let right_symbol =
        if dividing && is_compound_symbol(right) { format!("({})", right.symbol) } else { right.symbol.clone() };
    let symbol = format!("{}{}{right_symbol}", left.symbol, if dividing { "/" } else { "·" });
    Some(Unit::compound(symbol, factor, dimension, left.currency.clone().or_else(|| right.currency.clone())))
}

pub fn power(unit: &Unit, exponent: f64) -> Option<UnitRef> {
    let raised = unit.dimension()?.raised(exponent);
    let factor = unit.factor.powf(exponent);
    let money = raised.currency();
    if money.abs() > 1.0 || money.fract() != 0.0 || !factor.is_finite() || factor <= 0.0 {
        return None;
    }
    let symbol = if is_compound_symbol(unit) { format!("({})", unit.symbol) } else { unit.symbol.clone() };
    let suffix = if exponent == 2.0 {
        "²".to_owned()
    } else if exponent == 3.0 {
        "³".to_owned()
    } else {
        format!("^{}", copy_text(exponent))
    };
    Some(Unit::compound(symbol + &suffix, factor, raised, unit.currency.clone()))
}

fn is_compound_symbol(unit: &Unit) -> bool {
    unit.symbol.contains(['/', '·'])
}

// ---- Two units of one kind: `1.75 m to feet and inches` ----

/// The larger unit first.
pub fn mixed_pair(target: &str) -> Option<(UnitRef, UnitRef)> {
    let names: Vec<&str> = target.split(' ').filter(|n| !matches!(*n, "" | "and" | "&")).collect();
    let [first, second] = names[..] else { return None };
    let unit = |name: &str| get(name).or_else(|| get(&name.to_lowercase())).cloned();
    let (first, second) = (unit(first)?, unit(second)?);
    if first.category != second.category
        || first.factor == second.factor
        || matches!(first.category, Category::Temperature | Category::Compound)
    {
        return None;
    }
    Some(if first.factor > second.factor { (first, second) } else { (second, first) })
}

/// Durations keep whole smaller units; anything else keeps its fraction.
pub fn format_mixed(amount: f64, unit: &Unit, larger: &Unit, smaller: &Unit) -> Option<String> {
    let ratio = larger.factor / smaller.factor;
    let mut total = amount.abs() * unit.factor / smaller.factor;
    if !total.is_finite() {
        return None;
    }
    if unit.category == Category::Time {
        total = total.round();
    }
    let mut whole = (total / ratio).floor();
    let mut remainder = total - whole * ratio;
    if remainder < ratio * 1e-10 {
        remainder = 0.0;
    }
    // Display rounding can lift a remainder to a whole larger unit: 11.9999999999 in is a foot.
    if copy_text(remainder).parse::<f64>().is_ok_and(|shown| shown >= ratio) {
        whole += 1.0;
        remainder = 0.0;
    }
    let mut parts = vec![];
    if whole > 0.0 {
        parts.push(format!("{} {}", display(whole), larger.symbol));
    }
    if remainder > 0.0 || parts.is_empty() {
        parts.push(format!("{} {}", display(remainder), smaller.symbol));
    }
    Some(format!("{}{}", if amount < 0.0 { "-" } else { "" }, parts.join(" ")))
}
