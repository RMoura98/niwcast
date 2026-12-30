//! Ported from Tinycast: CalculatorEngine/CalcValue.swift and
//! CalculatorEngine/Expressions/CalcExpressionParser.swift.

use super::currency::{self, Converter, Currency, Rates};
use super::token::{tokenize, Op, Token};
use super::units::{self, Category, Dimension, Unit, UnitRef, MONEY, SCALAR};
use super::{math, quantity};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub enum Kind {
    Scalar,
    Unit(UnitRef),
    Money(Arc<Currency>),
}

#[derive(Debug, Clone)]
pub struct Value {
    pub amount: f64,
    pub kind: Kind,
    pub is_percent: bool,
    pub is_boolean: bool,
    /// `24.5 l / 350 km` lands on area's dimension, so only the division knows it was fuel.
    is_fuel_ratio: bool,
}

impl Value {
    pub fn new(amount: f64, kind: Kind) -> Self {
        Self { amount, kind, is_percent: false, is_boolean: false, is_fuel_ratio: false }
    }

    fn scalar(amount: f64) -> Self {
        Self::new(amount, Kind::Scalar)
    }

    pub fn effective(&self) -> f64 {
        if self.is_percent { self.amount / 100.0 } else { self.amount }
    }

    pub fn is_scalar(&self) -> bool {
        matches!(self.kind, Kind::Scalar)
    }

    /// A number on its own, neither a percentage nor a yes or no.
    fn is_plain(&self) -> bool {
        self.is_scalar() && !self.is_percent && !self.is_boolean
    }
}

pub static NO_RATES: Rates = Rates { fiat: None, crypto: None };

pub fn scalar(tokens: &[Token]) -> Option<f64> {
    value(tokens).filter(Value::is_scalar).map(|v| v.effective())
}

/// A phrase operand with its unit or currency kept; no exchange rates, so no conversion.
pub fn value(tokens: &[Token]) -> Option<Value> {
    Parser::new(tokens, &NO_RATES).parse().filter(|v| !v.is_boolean)
}

const UNARY_POWER: u8 = 25;
const COMPOSITE_POWER: u8 = 40;
/// Between `+` and `*`: `2 * 500 usd in eur` converts the product, `5 ft 3 in in cm` the height.
const CONVERSION_POWER: u8 = 15;
/// Not in Tinycast: brackets and signs nested deeper than this are refused, to spare the stack.
const MAX_DEPTH: u8 = 48;

pub struct Parser<'a> {
    pub tokens: &'a [Token],
    pub converter: Converter<'a>,
    position: usize,
    depth: u8,
    pub operations: usize,
    pub dimensions: usize,
    pub issue: Option<String>,
}

struct Binary {
    op: Op,
    power: u8,
    right_power: u8,
    consumes: bool,
}

impl<'a> Parser<'a> {
    pub fn new(tokens: &'a [Token], rates: &'a Rates) -> Self {
        Self {
            tokens,
            converter: Converter::new(rates),
            position: 0,
            depth: 0,
            operations: 0,
            dimensions: 0,
            issue: None,
        }
    }

    pub fn parse(&mut self) -> Option<Value> {
        let value = self.expression(0)?;
        if self.position != self.tokens.len() || !value.effective().is_finite() {
            return None;
        }
        if let Kind::Unit(unit) = &value.kind {
            let simple = unit.dimension().filter(|d| *d == SCALAR || *d == MONEY);
            if let Some(dimension) = simple.filter(|_| unit.category == Category::Compound) {
                if let Some(simplified) =
                    derived(value.effective() * unit.factor, dimension, Some(unit.clone()))
                {
                    self.operations += 1;
                    return Some(simplified);
                }
            }
        }
        Some(value)
    }

    fn current(&self) -> Option<&'a Token> {
        self.tokens.get(self.position)
    }

    fn at(&self, offset: usize) -> Option<&'a Token> {
        self.tokens.get(self.position + offset)
    }

    fn expression(&mut self, min_power: u8) -> Option<Value> {
        self.depth += 1;
        let value = if self.depth > MAX_DEPTH { None } else { self.expression_body(min_power) };
        self.depth -= 1;
        value
    }

    fn expression_body(&mut self, min_power: u8) -> Option<Value> {
        let mut left = self.operand()?;
        if !left.effective().is_finite() {
            return None;
        }
        loop {
            if CONVERSION_POWER >= min_power {
                if let Some((name, end)) = self.peek_conversion() {
                    self.position = end;
                    self.operations += 1;
                    left = self.converted(&left, &name)?;
                    continue;
                }
            }
            let Some(binary) = self.peek_binary(&left).filter(|b| b.power >= min_power) else {
                return Some(left);
            };
            self.position += usize::from(binary.consumes);
            self.operations += 1;
            let right = self.expression(binary.right_power)?;
            left = self.apply(binary.op, &left, &right, !binary.consumes)?;
            if !left.effective().is_finite() {
                return None;
            }
        }
    }

    /// A target that ends its scope stays trailing, so `10kg + 500g to lb` converts the whole sum.
    fn peek_conversion(&self) -> Option<(String, usize)> {
        self.current().filter(|t| t.is_connector())?;
        let target = quantity::conversion_prefix(self.tokens, self.position + 1)?;
        match self.tokens.get(target.1)? {
            Token::Op(next) if next.binding_power().is_some() => Some(target),
            _ => None,
        }
    }

    fn peek_binary(&self, left: &Value) -> Option<Binary> {
        let word = |op, power, right_power| Some(Binary { op, power, right_power, consumes: true });
        let product = Some(Binary { op: Op::Multiply, power: 20, right_power: 21, consumes: false });
        match self.current()? {
            Token::Op(Op::Open) => return product,
            Token::Op(op) => {
                let power = op.binding_power()?;
                return word(*op, power, power + u8::from(*op != Op::Power));
            }
            Token::Ident(name) => match name.as_str() {
                "mod" => return word(Op::Percent, 20, 21),
                "power" => return word(Op::Power, 30, 30),
                "xor" => return word(Op::BitXor, 6, 7),
                "of" => return word(Op::Multiply, 20, 21),
                "square" | "cube" if self.at(1).is_some_and(|t| t.is_word("root")) => return product,
                name if math::constant(name).is_some() || math::is_function(name) => return product,
                _ => {}
            },
            _ => {}
        }
        (!left.is_scalar() && self.starts_quantity()).then_some(Binary {
            op: Op::Add,
            power: COMPOSITE_POWER,
            right_power: COMPOSITE_POWER + 1,
            consumes: false,
        })
    }

    fn starts_quantity(&self) -> bool {
        match self.current() {
            Some(Token::Number(_) | Token::Compact(_) | Token::Int(..)) => true,
            Some(Token::Ident(name)) => {
                units::get(name).is_none() && currency::get(name).is_some() && self.number(1).is_some()
            }
            _ => false,
        }
    }

    fn number(&self, offset: usize) -> Option<f64> {
        self.at(offset)?.number()
    }

    fn fail<T>(&mut self, message: impl Into<String>) -> Option<T> {
        self.issue = Some(message.into());
        None
    }

    fn apply(&mut self, op: Op, left: &Value, right: &Value, implicit: bool) -> Option<Value> {
        if left.is_boolean || right.is_boolean {
            return None;
        }
        let scalars = left.is_scalar() && right.is_scalar();
        let (a, b) = (left.effective(), right.effective());
        match op {
            Op::Equal | Op::NotEqual | Op::Less | Op::Greater | Op::LessEqual | Op::GreaterEqual => {
                let b = self.comparable(right, left).filter(|b| b.is_finite())?;
                let result = match op {
                    Op::Equal => a == b,
                    Op::NotEqual => a != b,
                    Op::Less => a < b,
                    Op::Greater => a > b,
                    Op::LessEqual => a <= b,
                    _ => a >= b,
                };
                Some(Value { is_boolean: true, ..Value::scalar(f64::from(u8::from(result))) })
            }
            Op::Percent => scalars.then(|| Value::scalar(a % b)),
            Op::BitAnd | Op::BitOr | Op::BitXor | Op::ShiftLeft | Op::ShiftRight => {
                math::bitwise(op, a, b).filter(|_| scalars).map(Value::scalar)
            }
            Op::Add => self.add(left, right, 1.0, implicit),
            Op::Subtract => self.add(left, right, -1.0, implicit),
            Op::Multiply => self.multiply(left, right),
            Op::Divide => self.divide(left, right),
            Op::Power if right.is_scalar() => power(left, b),
            _ => None,
        }
    }

    fn add(&mut self, left: &Value, right: &Value, direction: f64, implicit: bool) -> Option<Value> {
        if right.is_percent {
            let output = left.effective() * (1.0 + direction * right.amount / 100.0);
            return Some(Value::new(output, left.kind.clone()));
        }
        let verb = if direction > 0.0 { "add" } else { "subtract" };
        let (kind, amount) = match (&left.kind, &right.kind) {
            (Kind::Unit(lhs), Kind::Unit(rhs)) => {
                if !lhs.is_compatible(rhs) {
                    let (l, r) = (lhs.category.label(), rhs.category.label());
                    return self.fail(format!("Cannot {verb} {l} and {r}."));
                }
                if lhs.category == Category::Temperature && lhs.symbol != rhs.symbol {
                    return self.fail("Cannot combine temperatures with different units.");
                }
                // `5 feet 3 inches` answers in its leading unit; `+` and `-` in the last.
                if implicit {
                    (&left.kind, left.amount + direction * self.measured(right.amount, rhs, lhs)?)
                } else {
                    (&right.kind, self.measured(left.amount, lhs, rhs)? + direction * right.amount)
                }
            }
            (Kind::Money(lhs), Kind::Money(rhs)) => {
                if implicit {
                    let converted = self.converter.convert(right.amount, rhs, lhs)?;
                    (&left.kind, left.amount + direction * converted)
                } else {
                    (&right.kind, self.converter.convert(left.amount, lhs, rhs)? + direction * right.amount)
                }
            }
            (Kind::Unit(lhs), Kind::Money(_)) => {
                return self.fail(format!("Cannot {verb} {} and Currency.", lhs.category.label()));
            }
            (Kind::Money(_), Kind::Unit(rhs)) => {
                return self.fail(format!("Cannot {verb} Currency and {}.", rhs.category.label()));
            }
            // A bare number takes the unit beside it; adjacency stays silent, being half typed.
            (lhs, rhs) => {
                let scalars = left.is_scalar() && right.is_scalar();
                if implicit && !scalars {
                    return None;
                }
                let kind = if left.is_scalar() { rhs } else { lhs };
                (kind, left.effective() + direction * right.effective())
            }
        };
        Some(Value::new(amount, kind.clone()))
    }

    fn multiply(&mut self, left: &Value, right: &Value) -> Option<Value> {
        let product = left.effective() * right.effective();
        match (&left.kind, &right.kind) {
            (Kind::Scalar, kind) | (kind, Kind::Scalar) => Some(Value::new(product, kind.clone())),
            (Kind::Money(_), Kind::Money(_)) => {
                self.fail("Multiplication of these unit values is not supported.")
            }
            _ => self.combine(left, right, false),
        }
    }

    fn divide(&mut self, left: &Value, right: &Value) -> Option<Value> {
        let (a, b) = (left.effective(), right.effective());
        if b == 0.0 {
            return None;
        }
        let quotient = |n: f64, d: f64, kind: &Kind| {
            let output = n / d;
            output.is_finite().then(|| Value::new(output, kind.clone()))
        };
        match (&left.kind, &right.kind) {
            (kind, Kind::Scalar) => quotient(a, b, kind),
            (Kind::Scalar, kind) => {
                let unit = arithmetic_unit(kind)?;
                let inverted = units::power(&unit, -1.0)?;
                let dimension = inverted.dimension()?;
                derived(a / (b * unit.factor), dimension, units::base(dimension).cloned().or(Some(inverted)))
            }
            (Kind::Unit(lhs), Kind::Unit(rhs)) => {
                if !lhs.is_compatible(rhs) || lhs.currency.is_some() || rhs.currency.is_some() {
                    let categories = (lhs.category, rhs.category);
                    let is_fuel_ratio = categories == (Category::Volume, Category::Length)
                        || categories == (Category::Length, Category::Volume);
                    return self.combine(left, right, true).map(|v| Value { is_fuel_ratio, ..v });
                }
                if lhs.category == Category::Temperature {
                    return self.fail("Division of temperature values is not supported.");
                }
                quotient(left.amount * lhs.factor, right.amount * rhs.factor, &Kind::Scalar)
            }
            (Kind::Money(lhs), Kind::Money(rhs)) => {
                let denominator = self.converter.convert(right.amount, rhs, lhs)?;
                quotient(left.amount, denominator, &Kind::Scalar)
            }
            _ => self.combine(left, right, true),
        }
    }

    fn combine(&mut self, left: &Value, right: &Value, dividing: bool) -> Option<Value> {
        let (lhs, mut rhs) = (arithmetic_unit(&left.kind)?, arithmetic_unit(&right.kind)?);
        let result = |amount: f64, rhs: &Unit| {
            let left = left.effective() * lhs.factor;
            if dividing { left / (amount * rhs.factor) } else { left * amount * rhs.factor }
        };
        let preferred = |rhs: &UnitRef| if dividing { None } else { units::product(&lhs, rhs) };
        if let (None, None, Some(a), Some(b)) =
            (&lhs.currency, &rhs.currency, lhs.dimension(), rhs.dimension())
        {
            let dimension = a.adding(b, if dividing { -1.0 } else { 1.0 });
            let unit = preferred(&rhs).or_else(|| units::base(dimension));
            if dimension == SCALAR || unit.is_some() {
                return derived(result(right.effective(), &rhs), dimension, unit.cloned());
            }
        }
        let mut amount = right.effective();
        if let (Some(source), Some(target)) = (rhs.currency.clone(), lhs.currency.clone()) {
            if source != target {
                let factor = self.converter.convert(1.0, &source, &target)?;
                let dimension = rhs.dimension()?;
                amount *= factor.powf(dimension.currency());
                let symbol = rhs.symbol.replace(&source.code, &target.code);
                rhs = Unit::compound(symbol, rhs.factor, dimension, Some(target));
            }
        }
        let Some((combined, dimension)) =
            units::combine(&lhs, &rhs, dividing).and_then(|c| c.dimension().map(|d| (c, d)))
        else {
            return self.fail("Multiplication of these unit values is not supported.");
        };
        let unit = preferred(&rhs).or_else(|| units::base(dimension)).cloned().unwrap_or(combined);
        derived(result(amount, &rhs), dimension, Some(unit))
    }

    fn operand(&mut self) -> Option<Value> {
        let mut value = self.prefix()?;
        loop {
            match self.current() {
                Some(Token::Ident(name)) => {
                    let Some(kind) = dimension_named(name).filter(|_| value.is_plain()) else {
                        return Some(value);
                    };
                    value.kind = kind;
                    self.dimensions += 1;
                    self.position += 1;
                }
                Some(Token::Op(op @ (Op::Multiply | Op::Divide))) => {
                    let Some((unit, end)) = self.unit_suffix(&value, *op == Op::Divide) else {
                        return Some(value);
                    };
                    value.kind = Kind::Unit(unit);
                    self.dimensions += 1;
                    self.position = end;
                }
                Some(Token::Op(Op::Percent)) => {
                    if !value.is_plain() {
                        return None;
                    }
                    value.is_percent = true;
                    self.position += 1;
                }
                Some(Token::Op(Op::Factorial)) => {
                    if !value.is_plain() {
                        return None;
                    }
                    value.amount = math::factorial(value.amount)?;
                    self.position += 1;
                }
                _ => return Some(value),
            }
        }
    }

    /// `5 usd / gallon`: a unit, not another amount, after the operator.
    fn unit_suffix(&self, value: &Value, dividing: bool) -> Option<(UnitRef, usize)> {
        self.at(1)?.ident()?;
        let unit = arithmetic_unit(&value.kind)?;
        let (next, end) = units::factor(self.tokens, self.position + 1)?;
        if self.tokens.get(end).is_some_and(|t| t.number().is_some()) {
            return None;
        }
        Some((units::combine(&unit, &next, dividing)?, end))
    }

    fn unary(&mut self) -> Option<Value> {
        self.position += 1;
        self.expression(UNARY_POWER).filter(|v| !v.is_boolean)
    }

    /// The operand of a function or root.
    fn argument(&mut self) -> Option<Value> {
        // Counted as nesting: `sqrt sqrt sqrt …` recurses without passing through `expression`.
        self.depth += 1;
        let value = if self.depth > MAX_DEPTH { None } else { self.operand() };
        self.depth -= 1;
        value.filter(|v| !v.is_boolean)
    }

    fn prefix(&mut self) -> Option<Value> {
        let name = match self.current()? {
            Token::Number(value) | Token::Compact(value) => {
                self.position += 1;
                return Some(Value::scalar(*value));
            }
            Token::Int(value, _) => {
                self.position += 1;
                return Some(Value::scalar(*value as f64));
            }
            Token::Op(Op::BitNot) => {
                let value = self.unary().filter(Value::is_scalar)?;
                return math::bitwise(Op::BitNot, value.effective(), 0.0).map(Value::scalar);
            }
            Token::Op(Op::Subtract) => {
                let value = self.unary()?;
                return Some(Value::new(-value.effective(), value.kind));
            }
            Token::Op(Op::Add) => return self.unary(),
            Token::Op(Op::Open) => return self.grouped(),
            Token::Ident(name) => name.as_str(),
            _ => return None,
        };
        if matches!(name, "square" | "cube") && self.at(1).is_some_and(|t| t.is_word("root")) {
            self.position += 2;
            self.position += usize::from(self.current().is_some_and(|t| t.is_word("of")));
            let value = self.argument()?;
            self.operations += 1;
            return root(value, if name == "square" { 2.0 } else { 3.0 });
        }
        if name == "root" {
            if let Some(degree) = self.number(1).filter(|_| self.at(2).is_some_and(|t| t.is_word("of"))) {
                self.position += 3;
                if degree < 2.0 || degree.fract() != 0.0 {
                    return None;
                }
                let value = self.argument()?;
                self.operations += 1;
                return root(value, degree);
            }
        }
        if let Some(constant) = math::constant(name) {
            self.position += 1;
            return Some(Value::scalar(constant));
        }
        if math::takes_many(name) && self.at(1) == Some(&Token::Op(Op::Open)) {
            return self.function_call(name);
        }
        if let Some(function) = math::function(name) {
            self.position += 1;
            return self.function_of_operand(name, function);
        }
        if let Some(unit) = units::get(name) {
            // `100 / s` is one second, as `(s)` is; only here, so `m s` keeps meaning a unit pair.
            let after_division =
                self.position > 0 && self.tokens[self.position - 1] == Token::Op(Op::Divide);
            if !after_division {
                return None;
            }
            self.position += 1;
            self.dimensions += 1;
            return Some(Value::new(1.0, Kind::Unit(unit.clone())));
        }
        let currency = currency::get(name)?;
        let amount = self.number(1)?;
        self.position += 2;
        self.dimensions += 1;
        Some(Value::new(amount, Kind::Money(currency.clone())))
    }

    fn function_of_operand(&mut self, name: &str, function: fn(f64) -> f64) -> Option<Value> {
        let argument = self.argument()?;
        self.operations += 1;
        if name == "log" && self.current().is_some_and(|t| t.is_word("base")) {
            self.position += 1;
            let base = self.argument().filter(|b| b.is_scalar() && argument.is_scalar())?;
            return math::evaluate("log", &[argument.effective(), base.effective()]).map(Value::scalar);
        }
        let number = |v: f64| v.is_finite().then(|| Value::scalar(v));
        match (&argument.kind, name) {
            (Kind::Scalar, _) => number(function(argument.effective())),
            (Kind::Unit(unit), "sin" | "cos" | "tan" | "cot" | "sec" | "csc")
                if unit.category == Category::Angle =>
            {
                number(function(argument.amount * unit.factor))
            }
            (_, "sqrt") => power(&argument, 0.5),
            (_, "cbrt") => root(argument, 3.0),
            (kind, "abs" | "floor" | "ceil" | "round" | "trunc") => {
                Some(Value::new(function(argument.amount), kind.clone()))
            }
            _ => None,
        }
    }

    fn function_call(&mut self, name: &str) -> Option<Value> {
        self.position += 2;
        let mut values = vec![];
        loop {
            let end = self.argument_end()?;
            values.push(self.scope(end).filter(|v| !v.is_boolean)?);
            self.position = end + 1;
            if self.tokens[end] == Token::Op(Op::Close) {
                break;
            }
        }
        self.operations += 1;
        let first = values.first()?.clone();
        let keeps_unit = math::keeps_unit(name);
        let mut amounts = vec![];
        for (index, value) in values.iter().enumerate() {
            if keeps_unit && !(name == "round" && index == 1) {
                amounts.push(self.comparable(value, &first)?);
            } else if value.is_scalar() {
                amounts.push(value.effective());
            } else {
                return None;
            }
        }
        let result = math::evaluate(name, &amounts)?;
        Some(Value::new(result, if keeps_unit { first.kind } else { Kind::Scalar }))
    }

    /// The comma or bracket that ends the argument at the current position.
    fn argument_end(&self) -> Option<usize> {
        let mut depth = 0;
        for (index, token) in self.tokens.iter().enumerate().skip(self.position) {
            match token {
                Token::Op(Op::Open) => depth += 1,
                Token::Op(Op::Close) if depth == 0 => return Some(index),
                Token::Op(Op::Close) => depth -= 1,
                Token::Comma if depth == 0 => return Some(index),
                _ => {}
            }
        }
        None
    }

    fn grouped(&mut self) -> Option<Value> {
        let mut depth = 0;
        let close = self.tokens[self.position..].iter().position(|token| {
            depth += match token {
                Token::Op(Op::Open) => 1,
                Token::Op(Op::Close) => -1,
                _ => 0,
            };
            depth == 0
        })?;
        let close = close + self.position;
        self.position += 1;
        let value = self.scope(close)?;
        self.position = close + 1;
        Some(value)
    }

    /// A group or argument is its own conversion scope, so `(20 sgd to usd) * 30` converts first.
    fn scope(&mut self, end: usize) -> Option<Value> {
        let target = quantity::conversion_target(self.tokens, self.position, end);
        let value = self.scoped_value(target.as_ref().map_or(end, |t| t.0))?;
        self.position = end;
        let Some((_, name)) = target else { return Some(value) };
        self.operations += 1;
        self.converted(&value, &name)
    }

    /// A lone unit or currency implies an amount of 1, the way `eur to usd` already does.
    fn scoped_value(&mut self, end: usize) -> Option<Value> {
        let inner = self.tokens.get(self.position..end)?;
        let lone = match inner {
            [Token::Ident(name)] => dimension_named(name),
            _ => None,
        };
        let starts_with_word = inner.first().is_some_and(|t| t.ident().is_some());
        let kind = lone.or_else(|| units::parse_expression(inner).filter(|_| starts_with_word).map(Kind::Unit));
        if let Some(kind) = kind {
            self.position = end;
            self.dimensions += 1;
            return Some(Value::new(1.0, kind));
        }
        self.expression(0).filter(|_| self.position == end)
    }

    fn comparable(&mut self, value: &Value, reference: &Value) -> Option<f64> {
        if value.is_boolean || reference.is_boolean {
            return None;
        }
        match (&reference.kind, &value.kind) {
            (Kind::Scalar, Kind::Scalar) => Some(value.effective()),
            (Kind::Unit(target), Kind::Unit(source)) if target.is_compatible(source) => {
                self.measured(value.effective(), source, target)
            }
            (Kind::Money(target), Kind::Money(source)) => {
                self.converter.convert(value.effective(), source, target)
            }
            _ => self.fail("Cannot compare values with different dimensions."),
        }
    }

    pub fn converted(&mut self, value: &Value, target: &str) -> Option<Value> {
        match &value.kind {
            Kind::Scalar => None,
            Kind::Unit(from) => {
                let amount = value.effective();
                let Some(to) = units::get(target).cloned().or_else(|| compound_target(target)) else {
                    currency::get(target)?;
                    return self.fail(format!("Cannot convert {} to Currency.", from.category.label()));
                };
                let output = if from.is_compatible(&to) {
                    self.measured(amount, from, &to).filter(|o| o.is_finite())?
                } else if units::is_reciprocal(from, &to, value.is_fuel_ratio) {
                    units::reciprocal(amount, from, &to)?
                } else if let Some(output) = units::arc(amount, from, &to) {
                    output
                } else {
                    let (from, to) = (from.category.label(), to.category.label());
                    return self.fail(format!("Cannot convert {from} to {to}."));
                };
                Some(Value::new(output, Kind::Unit(to)))
            }
            Kind::Money(from) => {
                if let Some(to) = currency::get(target) {
                    let output = self.converter.convert(value.amount, from, to)?;
                    return Some(Value::new(output, Kind::Money(to.clone())));
                }
                let to = units::get(target)?.category.label();
                self.fail(format!("Cannot convert Currency to {to}."))
            }
        }
    }

    fn measured(&mut self, mut amount: f64, from: &Unit, to: &Unit) -> Option<f64> {
        if let (Some(source), Some(target)) = (&from.currency, &to.currency) {
            if source != target {
                let factor = self.converter.convert(1.0, source, target)?;
                amount *= factor.powf(from.dimension()?.currency());
            }
        }
        Some(units::convert(amount, from, to))
    }
}

fn compound_target(name: &str) -> Option<UnitRef> {
    if !name.contains(' ') {
        return None;
    }
    units::parse_expression(&tokenize(name)?)
}

fn dimension_named(name: &str) -> Option<Kind> {
    match units::get(name) {
        Some(unit) => Some(Kind::Unit(unit.clone())),
        None => currency::get(name).map(|c| Kind::Money(c.clone())),
    }
}

fn arithmetic_unit(kind: &Kind) -> Option<UnitRef> {
    match kind {
        Kind::Scalar => None,
        Kind::Unit(unit) => Some(unit.clone()),
        Kind::Money(currency) => units::named(&currency.code.to_lowercase()),
    }
}

fn derived(amount: f64, dimension: Dimension, unit: Option<UnitRef>) -> Option<Value> {
    if !amount.is_finite() {
        return None;
    }
    if dimension == SCALAR {
        return Some(Value::scalar(amount));
    }
    let unit = unit.or_else(|| units::base(dimension).cloned())?;
    if let Some(currency) = unit.currency.clone().filter(|_| dimension == MONEY) {
        return Some(Value::new(amount, Kind::Money(currency)));
    }
    let output = amount / unit.factor;
    output.is_finite().then(|| Value::new(output, Kind::Unit(unit)))
}

/// Odd roots keep the sign, so `cube root of -8m3` is `-2 m` rather than no answer.
fn root(mut value: Value, degree: f64) -> Option<Value> {
    if degree % 2.0 != 1.0 || value.effective() >= 0.0 {
        return power(&value, 1.0 / degree);
    }
    value.amount = -value.amount;
    let mut result = power(&value, 1.0 / degree)?;
    result.amount = -result.amount;
    Some(result)
}

fn power(value: &Value, exponent: f64) -> Option<Value> {
    match &value.kind {
        Kind::Scalar => derived(value.effective().powf(exponent), SCALAR, None),
        Kind::Unit(unit) => {
            let raised = unit.dimension()?.raised(exponent);
            let to = units::base(raised).cloned().or_else(|| units::power(unit, exponent));
            derived((value.amount * unit.factor).powf(exponent), raised, to)
        }
        Kind::Money(_) => None,
    }
}
