//! The small condition language of `applies_when` and `blocked_when`
//! (04 §5). It compares profile fields, combines with `and`, `or` and
//! `not`, and asks whether any element of a list matches with
//! `any(list, condition)`. It cannot call, read or change anything.
//!
//! ```text
//! power.source == "ac" and not power.modern_standby
//! any(network, kind == "wired" and keywords has "*EEE")
//! ```
//!
//! Every field is checked against the profile schema when the catalogue is
//! parsed. An unknown field makes the result unknown unless the rest decides
//! it anyway (`false and unknown` is false, `true or unknown` is true).

use serde::{Serialize, Serializer};
use serde_json::Value;

use super::fields::{self, Field, Kind};
use crate::profile::{SystemProfile, UnknownReason};

/// The result of a condition: three-valued, because a field can be unknown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Truth {
    True,
    False,
    Unknown(UnknownReason),
}

impl Truth {
    fn from_bool(value: bool) -> Self {
        if value {
            Truth::True
        } else {
            Truth::False
        }
    }

    fn not(self) -> Self {
        match self {
            Truth::True => Truth::False,
            Truth::False => Truth::True,
            unknown => unknown,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConditionError {
    #[error("syntax error at character {at}: {message}")]
    Syntax { at: usize, message: String },
    #[error("`{0}` is not a field of the system profile")]
    UnknownField(String),
    #[error("`{field}` {message}")]
    Type { field: String, message: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CmpOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Literal {
    Bool(bool),
    Number(u64),
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Expr {
    Const(bool),
    Not(Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    /// A boolean field on its own.
    Flag(String),
    Compare(String, CmpOp, Literal),
    Has(String, String),
    Any(String, Box<Expr>),
}

/// A parsed, schema-checked condition. Serialized as its source text.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "specta", derive(specta::Type), specta(type = String))]
pub struct Condition {
    source: String,
    expr: Expr,
}

impl Serialize for Condition {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.source)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Ident(String),
    Text(String),
    Number(u64),
    Open,
    Close,
    Comma,
    Op(CmpOp),
}

fn syntax(at: usize, message: &str) -> ConditionError {
    ConditionError::Syntax {
        at,
        message: message.to_owned(),
    }
}

fn tokenize(source: &str) -> Result<Vec<(usize, Token)>, ConditionError> {
    let chars: Vec<(usize, char)> = source.char_indices().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let (at, c) = chars[i];
        let next = chars.get(i + 1).map(|(_, c)| *c);
        match c {
            c if c.is_whitespace() => i += 1,
            '(' | ')' | ',' => {
                tokens.push((
                    at,
                    match c {
                        '(' => Token::Open,
                        ')' => Token::Close,
                        _ => Token::Comma,
                    },
                ));
                i += 1;
            }
            '=' | '!' | '<' | '>' => {
                let (op, width) = match (c, next) {
                    ('=', Some('=')) => (CmpOp::Eq, 2),
                    ('!', Some('=')) => (CmpOp::Ne, 2),
                    ('<', Some('=')) => (CmpOp::Le, 2),
                    ('>', Some('=')) => (CmpOp::Ge, 2),
                    ('<', _) => (CmpOp::Lt, 1),
                    ('>', _) => (CmpOp::Gt, 1),
                    _ => return Err(syntax(at, "expected ==, !=, <, <=, > or >=")),
                };
                tokens.push((at, Token::Op(op)));
                i += width;
            }
            '"' => {
                let start = i + 1;
                let end = (start..chars.len())
                    .find(|&j| chars[j].1 == '"')
                    .ok_or_else(|| syntax(at, "unterminated text"))?;
                tokens.push((
                    at,
                    Token::Text(chars[start..end].iter().map(|(_, c)| c).collect()),
                ));
                i = end + 1;
            }
            c if c.is_ascii_digit() => {
                let end = (i..chars.len())
                    .find(|&j| !chars[j].1.is_ascii_digit())
                    .unwrap_or(chars.len());
                let text: String = chars[i..end].iter().map(|(_, c)| c).collect();
                let number = text
                    .parse()
                    .map_err(|_| syntax(at, "number is too large"))?;
                tokens.push((at, Token::Number(number)));
                i = end;
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let end = (i..chars.len())
                    .find(|&j| {
                        let c = chars[j].1;
                        !(c.is_ascii_alphanumeric() || c == '_' || c == '.')
                    })
                    .unwrap_or(chars.len());
                tokens.push((
                    at,
                    Token::Ident(chars[i..end].iter().map(|(_, c)| c).collect()),
                ));
                i = end;
            }
            _ => return Err(syntax(at, "unexpected character")),
        }
    }
    Ok(tokens)
}

struct Parser {
    tokens: Vec<(usize, Token)>,
    pos: usize,
    end: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos).map(|(_, t)| t)
    }

    fn at(&self) -> usize {
        self.tokens.get(self.pos).map_or(self.end, |(at, _)| *at)
    }

    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.pos).map(|(_, t)| t.clone());
        self.pos += 1;
        token
    }

    fn keyword(&self, word: &str) -> bool {
        matches!(self.peek(), Some(Token::Ident(w)) if w == word)
    }

    fn expect(&mut self, token: Token, what: &str) -> Result<(), ConditionError> {
        let at = self.at();
        if self.next() == Some(token) {
            Ok(())
        } else {
            Err(syntax(at, &format!("expected {what}")))
        }
    }

    fn or(&mut self, scope: &[Field]) -> Result<Expr, ConditionError> {
        let mut left = self.and(scope)?;
        while self.keyword("or") {
            self.pos += 1;
            left = Expr::Or(Box::new(left), Box::new(self.and(scope)?));
        }
        Ok(left)
    }

    fn and(&mut self, scope: &[Field]) -> Result<Expr, ConditionError> {
        let mut left = self.unary(scope)?;
        while self.keyword("and") {
            self.pos += 1;
            left = Expr::And(Box::new(left), Box::new(self.unary(scope)?));
        }
        Ok(left)
    }

    fn unary(&mut self, scope: &[Field]) -> Result<Expr, ConditionError> {
        if self.keyword("not") {
            self.pos += 1;
            return Ok(Expr::Not(Box::new(self.unary(scope)?)));
        }
        self.primary(scope)
    }

    fn primary(&mut self, scope: &[Field]) -> Result<Expr, ConditionError> {
        let at = self.at();
        match self.next() {
            Some(Token::Open) => {
                let inner = self.or(scope)?;
                self.expect(Token::Close, ")")?;
                Ok(inner)
            }
            Some(Token::Ident(word)) if word == "true" || word == "false" => {
                Ok(Expr::Const(word == "true"))
            }
            Some(Token::Ident(word)) if word == "any" => {
                self.expect(Token::Open, "( after any")?;
                let at = self.at();
                let Some(Token::Ident(list)) = self.next() else {
                    return Err(syntax(at, "expected a list field"));
                };
                let Some(Kind::List(element)) = fields::lookup(scope, &list) else {
                    return Err(match fields::lookup(scope, &list) {
                        None => ConditionError::UnknownField(list),
                        Some(_) => type_error(&list, "is not a list"),
                    });
                };
                self.expect(Token::Comma, ", after the list")?;
                let inner = self.or(element)?;
                self.expect(Token::Close, ")")?;
                Ok(Expr::Any(list, Box::new(inner)))
            }
            Some(Token::Ident(path)) => {
                let kind = fields::lookup(scope, &path)
                    .ok_or_else(|| ConditionError::UnknownField(path.clone()))?;
                self.after_field(path, kind)
            }
            _ => Err(syntax(at, "expected a field, not, any or (")),
        }
    }

    fn after_field(&mut self, path: String, kind: Kind) -> Result<Expr, ConditionError> {
        if self.keyword("has") {
            self.pos += 1;
            if kind != Kind::TextList {
                return Err(type_error(&path, "is not a list of text"));
            }
            let at = self.at();
            return match self.next() {
                Some(Token::Text(text)) => Ok(Expr::Has(path, text)),
                _ => Err(syntax(at, "expected text after has")),
            };
        }
        let Some(Token::Op(op)) = self.peek().cloned() else {
            return match kind {
                Kind::Bool => Ok(Expr::Flag(path)),
                _ => Err(type_error(&path, "is not true or false on its own")),
            };
        };
        self.pos += 1;
        let at = self.at();
        let literal = match self.next() {
            Some(Token::Text(text)) => Literal::Text(text),
            Some(Token::Number(number)) => Literal::Number(number),
            Some(Token::Ident(word)) if word == "true" || word == "false" => {
                Literal::Bool(word == "true")
            }
            _ => return Err(syntax(at, "expected text, a number, true or false")),
        };
        let ordering = !matches!(op, CmpOp::Eq | CmpOp::Ne);
        match (kind, &literal) {
            (Kind::Number, Literal::Number(_)) => {}
            (Kind::Bool, Literal::Bool(_)) if !ordering => {}
            (Kind::Text(allowed), Literal::Text(text)) if !ordering => {
                if !allowed.is_empty() && !allowed.contains(&text.as_str()) {
                    return Err(type_error(
                        &path,
                        &format!("is never \"{text}\" (one of {})", allowed.join(", ")),
                    ));
                }
            }
            _ => return Err(type_error(&path, "cannot be compared like that")),
        }
        Ok(Expr::Compare(path, op, literal))
    }
}

fn type_error(field: &str, message: &str) -> ConditionError {
    ConditionError::Type {
        field: field.to_owned(),
        message: message.to_owned(),
    }
}

impl Condition {
    /// Parses and checks a condition against the profile schema.
    pub fn parse(source: &str) -> Result<Self, ConditionError> {
        let mut parser = Parser {
            tokens: tokenize(source)?,
            pos: 0,
            end: source.len(),
        };
        let expr = parser.or(fields::ROOT)?;
        if parser.pos < parser.tokens.len() {
            return Err(syntax(parser.at(), "unexpected text after the condition"));
        }
        Ok(Self {
            source: source.to_owned(),
            expr,
        })
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn eval(&self, context: &Context) -> Truth {
        eval(&self.expr, &context.0)
    }
}

/// A `Probe` serializes as `{"known": x}` or `{"unknown": reason}`.
fn unwrap(value: &Value) -> Result<&Value, UnknownReason> {
    match value.as_object() {
        Some(map) if map.len() == 1 => {
            if let Some(known) = map.get("known") {
                Ok(known)
            } else if let Some(reason) = map.get("unknown") {
                Err(serde_json::from_value(reason.clone())
                    .unwrap_or_else(|_| UnknownReason::Failed(reason.to_string())))
            } else {
                Ok(value)
            }
        }
        _ => Ok(value),
    }
}

pub(crate) fn resolve<'a>(scope: &'a Value, path: &str) -> Result<&'a Value, UnknownReason> {
    let mut value = scope;
    for segment in path.split('.') {
        value = unwrap(value)?
            .get(segment)
            .ok_or_else(|| UnknownReason::Failed(format!("profile has no field {path}")))?;
    }
    unwrap(value)
}

fn wrong_type(path: &str) -> Truth {
    Truth::Unknown(UnknownReason::Failed(format!(
        "profile field {path} has an unexpected type"
    )))
}

fn eval(expr: &Expr, scope: &Value) -> Truth {
    match expr {
        Expr::Const(value) => Truth::from_bool(*value),
        Expr::Not(inner) => eval(inner, scope).not(),
        Expr::And(left, right) => match (eval(left, scope), eval(right, scope)) {
            (Truth::False, _) | (_, Truth::False) => Truth::False,
            (Truth::Unknown(reason), _) | (_, Truth::Unknown(reason)) => Truth::Unknown(reason),
            _ => Truth::True,
        },
        Expr::Or(left, right) => match (eval(left, scope), eval(right, scope)) {
            (Truth::True, _) | (_, Truth::True) => Truth::True,
            (Truth::Unknown(reason), _) | (_, Truth::Unknown(reason)) => Truth::Unknown(reason),
            _ => Truth::False,
        },
        Expr::Flag(path) => match resolve(scope, path) {
            Ok(value) => value
                .as_bool()
                .map_or_else(|| wrong_type(path), Truth::from_bool),
            Err(reason) => Truth::Unknown(reason),
        },
        Expr::Compare(path, op, literal) => match resolve(scope, path) {
            Ok(value) => compare(path, value, *op, literal),
            Err(reason) => Truth::Unknown(reason),
        },
        Expr::Has(path, text) => match resolve(scope, path) {
            Ok(Value::Array(items)) => {
                Truth::from_bool(items.iter().any(|item| item.as_str() == Some(text)))
            }
            Ok(_) => wrong_type(path),
            Err(reason) => Truth::Unknown(reason),
        },
        Expr::Any(path, inner) => match resolve(scope, path) {
            Ok(Value::Array(items)) => {
                let mut unknown = None;
                for item in items {
                    match eval(inner, item) {
                        Truth::True => return Truth::True,
                        Truth::Unknown(reason) => unknown = unknown.or(Some(reason)),
                        Truth::False => {}
                    }
                }
                unknown.map_or(Truth::False, Truth::Unknown)
            }
            Ok(_) => wrong_type(path),
            Err(reason) => Truth::Unknown(reason),
        },
    }
}

fn compare(path: &str, value: &Value, op: CmpOp, literal: &Literal) -> Truth {
    let ordering = match (value, literal) {
        (Value::Number(n), Literal::Number(expected)) => match n.as_u64() {
            Some(actual) => actual.cmp(expected),
            None => return wrong_type(path),
        },
        (Value::String(actual), Literal::Text(expected)) => {
            return Truth::from_bool(match op {
                CmpOp::Eq => actual == expected,
                _ => actual != expected,
            })
        }
        (Value::Bool(actual), Literal::Bool(expected)) => {
            return Truth::from_bool(match op {
                CmpOp::Eq => actual == expected,
                _ => actual != expected,
            })
        }
        _ => return wrong_type(path),
    };
    Truth::from_bool(match op {
        CmpOp::Eq => ordering.is_eq(),
        CmpOp::Ne => ordering.is_ne(),
        CmpOp::Lt => ordering.is_lt(),
        CmpOp::Le => ordering.is_le(),
        CmpOp::Gt => ordering.is_gt(),
        CmpOp::Ge => ordering.is_ge(),
    })
}

/// The profile as conditions see it, with the derived fields added.
pub struct Context(pub(crate) Value);

impl Context {
    pub fn new(profile: &SystemProfile) -> Self {
        let mut value = serde_json::to_value(profile).unwrap_or(Value::Null);
        let x3d = serde_json::to_value(x3d_dual_ccd(profile)).unwrap_or(Value::Null);
        if let Some(cpu) = value.get_mut("cpu").and_then(Value::as_object_mut) {
            cpu.insert("x3d_dual_ccd".to_owned(), x3d);
        }
        if let (crate::profile::Probe::Known(gpus), Some(values)) = (
            &profile.gpus,
            value
                .pointer_mut("/gpus/known")
                .and_then(Value::as_array_mut),
        ) {
            for (gpu, entry) in gpus.iter().zip(values.iter_mut()) {
                let fg = serde_json::to_value(frame_generation(gpu)).unwrap_or(Value::Null);
                if let Some(entry) = entry.as_object_mut() {
                    entry.insert("frame_generation".to_owned(), fg);
                }
            }
        }
        Self(value)
    }
}

/// NVIDIA GeForce RTX 40 and newer can use DLSS Frame Generation, which
/// needs hardware-accelerated GPU scheduling (03 §4.2, kilde 31).
fn frame_generation(gpu: &crate::profile::GpuInfo) -> crate::profile::Probe<bool> {
    use crate::profile::{GpuVendor, Probe};
    if gpu.vendor != GpuVendor::Nvidia {
        return Probe::Known(false);
    }
    match &gpu.name {
        Probe::Known(name) => {
            let model = name
                .split_once("RTX ")
                .and_then(|(_, rest)| rest.split(|c: char| !c.is_ascii_digit()).next())
                .and_then(|digits| (digits.len() == 4).then(|| digits.parse::<u32>().ok()))
                .flatten();
            Probe::Known(name.contains("GeForce") && model.is_some_and(|m| m >= 4000))
        }
        Probe::Unknown(reason) => Probe::Unknown(reason.clone()),
    }
}

/// An AMD processor with two L3 caches of different sizes is an X3D part
/// with two chiplets, where only one has the extra cache (04 §5, 03 §4.1).
fn x3d_dual_ccd(profile: &SystemProfile) -> crate::profile::Probe<bool> {
    use crate::profile::{CpuVendor, Probe};
    if profile.cpu.vendor != CpuVendor::Amd {
        return Probe::Known(false);
    }
    match &profile.cpu.l3_cache_bytes {
        Probe::Known(caches) => Probe::Known(
            caches.len() >= 2 && caches.iter().any(|size| Some(size) != caches.first()),
        ),
        Probe::Unknown(reason) => Probe::Unknown(reason.clone()),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use super::*;
    use serde_json::json;

    fn eval_on(source: &str, profile: Value) -> Truth {
        Condition::parse(source).unwrap().eval(&Context(profile))
    }

    #[test]
    fn frame_generation_is_geforce_rtx_40_and_newer() {
        use crate::profile::{GpuInfo, GpuVendor, Probe};
        let gpu = |vendor, name: &str| GpuInfo {
            vendor,
            name: Probe::Known(name.to_owned()),
            kind: Probe::Unknown(UnknownReason::NotSupported),
            dedicated_memory_bytes: Probe::Unknown(UnknownReason::NotSupported),
            driver_version: Probe::Unknown(UnknownReason::NotSupported),
            driver_date: Probe::Unknown(UnknownReason::NotSupported),
            hags_supported: Probe::Known(true),
        };
        for (vendor, name, expected) in [
            (GpuVendor::Nvidia, "NVIDIA GeForce RTX 4070", true),
            (
                GpuVendor::Nvidia,
                "NVIDIA GeForce RTX 4060 Laptop GPU",
                true,
            ),
            (GpuVendor::Nvidia, "NVIDIA GeForce RTX 5090", true),
            (GpuVendor::Nvidia, "NVIDIA GeForce RTX 3080 Ti", false),
            (GpuVendor::Nvidia, "NVIDIA GeForce GTX 1660 SUPER", false),
            (GpuVendor::Nvidia, "NVIDIA RTX 4000 Ada Generation", false),
            (GpuVendor::Amd, "AMD Radeon RX 9070 XT", false),
        ] {
            assert_eq!(
                frame_generation(&gpu(vendor, name)),
                Probe::Known(expected),
                "{name}"
            );
        }
        let mut unknown = gpu(GpuVendor::Nvidia, "");
        unknown.name = Probe::Unknown(UnknownReason::NeedsElevation);
        assert_eq!(
            frame_generation(&unknown),
            Probe::Unknown(UnknownReason::NeedsElevation)
        );
    }

    #[test]
    fn three_valued_logic_follows_04_5() {
        let profile = json!({
            "power": { "modern_standby": { "unknown": "needs_elevation" }, "source": { "known": "ac" } }
        });
        assert_eq!(
            eval_on("power.modern_standby", profile.clone()),
            Truth::Unknown(UnknownReason::NeedsElevation)
        );
        assert_eq!(
            eval_on("false and power.modern_standby", profile.clone()),
            Truth::False
        );
        assert_eq!(
            eval_on("true or power.modern_standby", profile.clone()),
            Truth::True
        );
        assert_eq!(
            eval_on("not power.modern_standby", profile.clone()),
            Truth::Unknown(UnknownReason::NeedsElevation)
        );
        assert_eq!(
            eval_on("power.source == \"ac\" and true", profile),
            Truth::True
        );
    }

    #[test]
    fn any_and_has_look_into_lists() {
        let profile = json!({ "network": { "known": [
            { "kind": "wireless", "keywords": { "known": ["*PacketCoalescing"] } },
            { "kind": "wired", "keywords": { "known": ["*EEE", "*SpeedDuplex"] } }
        ]}});
        assert_eq!(
            eval_on(
                "any(network, kind == \"wired\" and keywords has \"*EEE\")",
                profile.clone()
            ),
            Truth::True
        );
        assert_eq!(
            eval_on(
                "any(network, kind == \"wireless\" and keywords has \"*EEE\")",
                profile
            ),
            Truth::False
        );
        let empty = json!({ "network": { "known": [] } });
        assert_eq!(
            eval_on("any(network, kind == \"wired\")", empty),
            Truth::False
        );
    }

    #[test]
    fn numbers_compare_in_order() {
        let profile = json!({ "os": { "build": 26100 } });
        assert_eq!(eval_on("os.build >= 26100", profile.clone()), Truth::True);
        assert_eq!(eval_on("os.build > 26100", profile), Truth::False);
    }

    #[test]
    fn the_schema_rejects_what_does_not_exist() {
        assert_eq!(
            Condition::parse("cpu.turbo"),
            Err(ConditionError::UnknownField("cpu.turbo".into()))
        );
        assert!(matches!(
            Condition::parse("cpu.vendor == \"amdd\""),
            Err(ConditionError::Type { .. })
        ));
        assert!(matches!(
            Condition::parse("cpu.vendor"),
            Err(ConditionError::Type { .. })
        ));
        assert!(matches!(
            Condition::parse("any(gpus, keywords has \"x\")"),
            Err(ConditionError::UnknownField(_))
        ));
        assert!(matches!(
            Condition::parse("os.build >= "),
            Err(ConditionError::Syntax { .. })
        ));
        assert!(matches!(
            Condition::parse("cpu.hybrid cpu.hybrid"),
            Err(ConditionError::Syntax { .. })
        ));
    }
}
