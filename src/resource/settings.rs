//! Resource settings (ADR 0130): what `[settings]` of `resource.toml` declares, and the value each setting takes when the
//! resource starts: the operator's, from `[resources.settings.<resource>]` of `server.toml`, or the default.

use std::collections::BTreeMap;
use std::fmt;

use serde::Deserialize;

/// The longest name of a setting.
pub(crate) const MAX_SETTING_NAME: usize = 32;

/// One setting a resource declares: its type, its default, the range of a number and what it does, for the operator.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Declared {
    #[serde(rename = "type")]
    kind: Kind,
    default: toml::Value,
    min: Option<toml::Value>,
    max: Option<toml::Value>,
    description: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Boolean,
    Integer,
    Number,
    String,
}

/// A setting's value, as `dlmp.setting` returns it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Value {
    Boolean(bool),
    Integer(i64),
    Number(f64),
    String(String),
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Boolean(b) => write!(f, "{b}"),
            Value::Integer(i) => write!(f, "{i}"),
            Value::Number(n) => write!(f, "{n}"),
            Value::String(s) => write!(f, "{s:?}"),
        }
    }
}

impl Kind {
    fn shown(self) -> &'static str {
        match self {
            Kind::Boolean => "a boolean",
            Kind::Integer => "an integer",
            Kind::Number => "a number",
            Kind::String => "a string",
        }
    }

    /// `value` as a value of this kind: an integer also stands for a number, and nothing else converts.
    fn value(self, value: &toml::Value) -> Result<Value, String> {
        match (self, value) {
            (Kind::Boolean, toml::Value::Boolean(b)) => Ok(Value::Boolean(*b)),
            (Kind::Integer, toml::Value::Integer(i)) => Ok(Value::Integer(*i)),
            (Kind::Number, toml::Value::Integer(i)) => Ok(Value::Number(*i as f64)),
            (Kind::Number, toml::Value::Float(n)) if n.is_finite() => Ok(Value::Number(*n)),
            (Kind::Number, toml::Value::Float(n)) => Err(format!("must be a finite number, not {n}")),
            (Kind::String, toml::Value::String(s)) => Ok(Value::String(s.clone())),
            (kind, other) => Err(format!("must be {}, not {}", kind.shown(), shown_toml(other))),
        }
    }
}

fn shown_toml(value: &toml::Value) -> &'static str {
    match value {
        toml::Value::String(_) => "a string",
        toml::Value::Integer(_) => "an integer",
        toml::Value::Float(_) => "a fractional number",
        toml::Value::Boolean(_) => "a boolean",
        toml::Value::Datetime(_) => "a date",
        toml::Value::Array(_) => "an array",
        toml::Value::Table(_) => "a table",
    }
}

// Both are of one numeric kind: `Kind::value` made them for the same setting.
fn below(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Integer(a), Value::Integer(b)) => a < b,
        (Value::Number(a), Value::Number(b)) => a < b,
        _ => false,
    }
}

impl Declared {
    fn bound(&self, bound: Option<&toml::Value>, which: &str) -> Result<Option<Value>, String> {
        bound
            .map(|b| self.kind.value(b).map_err(|e| format!("{which} {e}")))
            .transpose()
    }

    /// `value` as this setting's value: of its type and within its range.
    fn value(&self, value: &toml::Value) -> Result<Value, String> {
        let value = self.kind.value(value)?;
        let min = self.bound(self.min.as_ref(), "min")?;
        let max = self.bound(self.max.as_ref(), "max")?;
        let low = min.as_ref().is_some_and(|min| below(&value, min));
        let high = max.as_ref().is_some_and(|max| below(max, &value));
        match (min, max) {
            (Some(min), Some(max)) if low || high => Err(format!("must be {min}..{max}, got {value}")),
            (Some(min), None) if low => Err(format!("must be at least {min}, got {value}")),
            (None, Some(max)) if high => Err(format!("must be at most {max}, got {value}")),
            _ => Ok(value),
        }
    }

    fn check(&self) -> Result<(), String> {
        if self.description.trim().is_empty() {
            return Err("description must not be empty".into());
        }
        if !matches!(self.kind, Kind::Integer | Kind::Number) && (self.min.is_some() || self.max.is_some()) {
            return Err(format!("{} setting takes no min or max", self.kind.shown()));
        }
        let min = self.bound(self.min.as_ref(), "min")?;
        let max = self.bound(self.max.as_ref(), "max")?;
        if let (Some(min), Some(max)) = (&min, &max)
            && below(max, min)
        {
            return Err(format!("min {min} is above max {max}"));
        }
        self.value(&self.default)
            .map(|_| ())
            .map_err(|e| format!("default {e}"))
    }
}

/// Whether `name` names a setting: `[a-z0-9_]`, 1..=MAX_SETTING_NAME bytes, so the operator writes it as a bare TOML key.
fn name_ok(name: &str) -> bool {
    (1..=MAX_SETTING_NAME).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// The declarations' own errors: a bad name, no description, a range on a boolean or a string, a default of another type
/// or outside the range.
pub(crate) fn check(declared: &BTreeMap<String, Declared>) -> Result<(), String> {
    for (name, setting) in declared {
        if !name_ok(name) {
            return Err(format!(
                "setting '{name}' needs a name of [a-z0-9_], 1..{MAX_SETTING_NAME} bytes"
            ));
        }
        setting.check().map_err(|e| format!("setting '{name}': {e}"))?;
    }
    Ok(())
}

/// The value of every declared setting: the operator's from `values`, else the default. A value for a setting the resource
/// does not declare, of another type or outside the range fails, and the error names the setting.
pub(crate) fn resolve(
    declared: &BTreeMap<String, Declared>,
    values: Option<&toml::Table>,
) -> Result<BTreeMap<String, Value>, String> {
    if let Some(key) = values.and_then(|values| values.keys().find(|key| !declared.contains_key(*key))) {
        let names = declared.keys().map(String::as_str).collect::<Vec<_>>();
        let declares = if names.is_empty() {
            "it declares none".to_string()
        } else {
            format!("it declares {}", names.join(", "))
        };
        return Err(format!("'{key}' is not a setting of the resource; {declares}"));
    }
    declared
        .iter()
        .map(|(name, setting)| {
            let value = match values.and_then(|values| values.get(name)) {
                Some(value) => setting.value(value),
                None => setting.value(&setting.default).map_err(|e| format!("default {e}")),
            };
            value
                .map(|value| (name.clone(), value))
                .map_err(|e| format!("{name}: {e}"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn declared(text: &str) -> Result<BTreeMap<String, Declared>, String> {
        let declared: BTreeMap<String, Declared> = toml::from_str(text).map_err(|e| e.to_string())?;
        check(&declared)?;
        Ok(declared)
    }

    fn values(text: &str) -> toml::Table {
        toml::from_str(text).expect("values")
    }

    const DECLARED: &str = r#"
        [distance]
        type = "number"
        default = 40
        min = 1
        max = 50
        description = "How far a line carries, in meters."
        [rounds]
        type = "integer"
        default = 3
        min = 1
        description = "Rounds of a match."
        [greeting]
        type = "string"
        default = "Welcome"
        description = "What a joining player reads."
        [hardcore]
        type = "boolean"
        default = false
        description = "No health regeneration."
    "#;

    #[test]
    fn every_setting_takes_its_default_without_a_value_of_the_operator() {
        let declared = declared(DECLARED).expect("declared");
        let resolved = resolve(&declared, None).expect("resolves");
        assert_eq!(resolved["distance"], Value::Number(40.0));
        assert_eq!(resolved["rounds"], Value::Integer(3));
        assert_eq!(resolved["greeting"], Value::String("Welcome".into()));
        assert_eq!(resolved["hardcore"], Value::Boolean(false));
        assert_eq!(resolve(&declared, Some(&values(""))).expect("resolves"), resolved);
    }

    #[test]
    fn the_operator_s_value_overrides_the_default_and_an_integer_stands_for_a_number() {
        let declared = declared(DECLARED).expect("declared");
        let resolved = resolve(
            &declared,
            Some(&values("distance = 25\nrounds = 7\ngreeting = \"Hi\"\nhardcore = true")),
        )
        .expect("resolves");
        assert_eq!(resolved["distance"], Value::Number(25.0));
        assert_eq!(resolved["rounds"], Value::Integer(7));
        assert_eq!(resolved["greeting"], Value::String("Hi".into()));
        assert_eq!(resolved["hardcore"], Value::Boolean(true));
        let resolved = resolve(&declared, Some(&values("distance = 12.5"))).expect("resolves");
        assert_eq!(resolved["distance"], Value::Number(12.5));
        assert_eq!(resolved["rounds"], Value::Integer(3), "the rest keep their defaults");
    }

    #[test]
    fn a_value_of_another_type_fails_naming_the_setting() {
        let declared = declared(DECLARED).expect("declared");
        let failed = |text: &str| resolve(&declared, Some(&values(text))).expect_err(text);
        assert_eq!(failed("distance = \"far\""), "distance: must be a number, not a string");
        assert_eq!(
            failed("rounds = 2.5"),
            "rounds: must be an integer, not a fractional number"
        );
        assert_eq!(failed("hardcore = 1"), "hardcore: must be a boolean, not an integer");
        assert_eq!(failed("greeting = [\"a\"]"), "greeting: must be a string, not an array");
        assert_eq!(failed("distance = nan"), "distance: must be a finite number, not NaN");
    }

    #[test]
    fn a_value_outside_the_range_fails_and_the_bounds_hold() {
        let all = declared(DECLARED).expect("declared");
        let failed = |text: &str| resolve(&all, Some(&values(text))).expect_err(text);
        assert_eq!(failed("distance = 51"), "distance: must be 1..50, got 51");
        assert_eq!(failed("distance = 0.5"), "distance: must be 1..50, got 0.5");
        assert_eq!(failed("rounds = 0"), "rounds: must be at least 1, got 0");
        for edge in [
            "distance = 1",
            "distance = 50",
            "rounds = 1",
            "rounds = 9223372036854775807",
        ] {
            assert!(resolve(&all, Some(&values(edge))).is_ok(), "{edge}");
        }
        let only_max =
            declared("[ping]\ntype = \"integer\"\ndefault = 100\nmax = 500\ndescription = \"Highest ping.\"")
                .expect("declared");
        assert_eq!(
            resolve(&only_max, Some(&values("ping = 501"))).expect_err("over"),
            "ping: must be at most 500, got 501"
        );
    }

    #[test]
    fn a_key_the_resource_does_not_declare_fails_with_the_names_it_does() {
        let declared = declared(DECLARED).expect("declared");
        assert_eq!(
            resolve(&declared, Some(&values("distnace = 30"))).expect_err("typo"),
            "'distnace' is not a setting of the resource; it declares distance, greeting, hardcore, rounds"
        );
        assert_eq!(
            resolve(&BTreeMap::new(), Some(&values("distance = 30"))).expect_err("none"),
            "'distance' is not a setting of the resource; it declares none"
        );
    }

    #[test]
    fn a_declaration_is_checked_before_any_value() {
        let failed = |text: &str| declared(text).expect_err(text);
        let setting = |body: &str| format!("[s]\n{body}\ndescription = \"A setting.\"");
        assert!(failed(&setting("type = \"list\"\ndefault = 1")).contains("unknown variant"));
        assert!(failed("[s]\ntype = \"integer\"\ndefault = 1").contains("description"));
        assert!(failed(&setting("type = \"integer\"")).contains("default"));
        assert!(failed(&setting("type = \"integer\"\ndefault = 1\nstep = 1")).contains("unknown field"));
        assert_eq!(
            failed("[s]\ntype = \"integer\"\ndefault = 1\ndescription = \" \""),
            "setting 's': description must not be empty"
        );
        assert_eq!(
            failed(&setting("type = \"integer\"\ndefault = \"1\"")),
            "setting 's': default must be an integer, not a string"
        );
        assert_eq!(
            failed(&setting("type = \"string\"\ndefault = \"a\"\nmax = 3")),
            "setting 's': a string setting takes no min or max"
        );
        assert_eq!(
            failed(&setting("type = \"boolean\"\ndefault = true\nmin = 0")),
            "setting 's': a boolean setting takes no min or max"
        );
        assert_eq!(
            failed(&setting("type = \"integer\"\ndefault = 1\nmin = 0.5")),
            "setting 's': min must be an integer, not a fractional number"
        );
        assert_eq!(
            failed(&setting("type = \"number\"\ndefault = 5\nmin = 10\nmax = 1")),
            "setting 's': min 10 is above max 1"
        );
        assert_eq!(
            failed(&setting("type = \"number\"\ndefault = 0\nmin = 1\nmax = 10")),
            "setting 's': default must be 1..10, got 0"
        );
        assert_eq!(
            failed(&setting("type = \"number\"\ndefault = inf")),
            "setting 's': default must be a finite number, not inf"
        );
        for name in ["Distance", "say-distance", "", &"a".repeat(MAX_SETTING_NAME + 1)] {
            let text = format!("[\"{name}\"]\ntype = \"boolean\"\ndefault = true\ndescription = \"A setting.\"");
            assert!(failed(&text).contains("needs a name of [a-z0-9_]"), "{name}");
        }
        let longest = format!(
            "[{}]\ntype = \"boolean\"\ndefault = true\ndescription = \"A setting.\"",
            "a".repeat(MAX_SETTING_NAME)
        );
        assert!(declared(&longest).is_ok());
    }
}
