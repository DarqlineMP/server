//! Pawn source: the statements that call `CreateObject`, `CreateDynamicObject` and `RemoveBuildingForPlayer`. The source
//! is not compiled: arguments must be number literals, and every other call that ends a statement is reported.

use super::{Entry, Report, SourceObject, SourceRemoval, integer, number};

const MATERIALS: &str = "materials and text on objects are not imported";
const VEHICLES: &str = "vehicles are not imported";
const PICKUPS: &str = "pickups are not imported";

/// Calls a mapping often has besides its objects, and why they are left out.
const LEFT_OUT: [(&str, &str); 19] = [
    ("SetObjectMaterial", MATERIALS),
    ("SetObjectMaterialText", MATERIALS),
    ("SetDynamicObjectMaterial", MATERIALS),
    ("SetDynamicObjectMaterialText", MATERIALS),
    ("SetPlayerObjectMaterial", MATERIALS),
    ("SetPlayerObjectMaterialText", MATERIALS),
    ("CreateVehicle", VEHICLES),
    ("AddStaticVehicle", VEHICLES),
    ("AddStaticVehicleEx", VEHICLES),
    ("CreateDynamicVehicle", VEHICLES),
    ("CreatePickup", PICKUPS),
    ("AddStaticPickup", PICKUPS),
    ("CreateDynamicPickup", PICKUPS),
    ("CreatePlayerObject", "objects of one player are not imported"),
    (
        "CreateDynamicObjectEx",
        "objects with lists of worlds, interiors or players are not imported",
    ),
    ("AttachObjectToObject", "attachments are not imported"),
    ("AttachDynamicObjectToObject", "attachments are not imported"),
    ("Create3DTextLabel", "3D text labels are not imported"),
    ("CreateDynamic3DTextLabel", "3D text labels are not imported"),
];

const KEYWORDS: [&str; 8] = ["if", "for", "while", "switch", "return", "sizeof", "defined", "tagof"];

const CREATE_OBJECT: [&str; 8] = ["modelid", "x", "y", "z", "rx", "ry", "rz", "drawdistance"];
const CREATE_DYNAMIC_OBJECT: [&str; 14] = [
    "modelid",
    "x",
    "y",
    "z",
    "rx",
    "ry",
    "rz",
    "worldid",
    "interiorid",
    "playerid",
    "streamdistance",
    "drawdistance",
    "areaid",
    "priority",
];
const REMOVE_BUILDING: [&str; 6] = ["playerid", "modelid", "fx", "fy", "fz", "fradius"];

/// A statement that ends with `;`, without comments, and the line it starts on.
struct Statement {
    line: usize,
    text: String,
}

pub(super) fn parse(text: &str, report: &mut Report) -> Vec<Entry> {
    let mut entries = Vec::new();
    for statement in statements(text) {
        let Some((name, args)) = call(&statement.text) else {
            continue;
        };
        let line = statement.line;
        match name {
            "CreateObject" | "CreateDynamicObject" => {
                if let Some(object) = object(name, &args, line, report) {
                    entries.push(Entry::Object(object));
                }
            }
            "RemoveBuildingForPlayer" => {
                if let Some(removal) = removal(&args, line, report) {
                    entries.push(Entry::Removal(removal));
                }
            }
            _ => match LEFT_OUT.iter().find(|(n, _)| *n == name) {
                Some((_, reason)) => report.skip(*reason, line),
                None => report.skip(format!("{name} is not part of a mapping"), line),
            },
        }
    }
    entries
}

/// Splits the source into statements: comments and preprocessor lines go, and text up to `{` or `}` is a header or a
/// block boundary rather than a statement. Semicolons are optional in Pawn, so a line that ends a call ends a statement
/// too, unless a `{` follows it: then it was a function header.
fn statements(text: &str) -> Vec<Statement> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut start = None;
    let mut ended: Option<Statement> = None;
    let mut line = 1;
    let mut depth = 0i32;
    let mut at_line_start = true;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\n' => {
                if depth <= 0
                    && current.trim_end().ends_with(')')
                    && let Some(line) = start.take()
                {
                    ended = Some(Statement {
                        line,
                        text: std::mem::take(&mut current),
                    });
                }
                line += 1;
                at_line_start = true;
                current.push(' ');
                continue;
            }
            '#' if at_line_start => {
                while chars.peek().is_some_and(|c| *c != '\n') {
                    chars.next();
                }
                continue;
            }
            '/' if chars.peek() == Some(&'/') => {
                while chars.peek().is_some_and(|c| *c != '\n') {
                    chars.next();
                }
                continue;
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = '\0';
                for c in chars.by_ref() {
                    if c == '\n' {
                        line += 1;
                    }
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
                current.push(' ');
                continue;
            }
            c if c.is_whitespace() => {
                current.push(' ');
                continue;
            }
            _ => {}
        }
        at_line_start = false;
        if let Some(statement) = ended.take()
            && c != '{'
        {
            out.push(statement);
        }
        start.get_or_insert(line);
        match c {
            '"' | '\'' => {
                current.push(c);
                while let Some(s) = chars.next() {
                    current.push(s);
                    match s {
                        '\\' => {
                            if let Some(escaped) = chars.next() {
                                current.push(escaped);
                            }
                        }
                        '\n' => line += 1,
                        s if s == c => break,
                        _ => {}
                    }
                }
            }
            '(' | '[' => {
                depth += 1;
                current.push(c);
            }
            ')' | ']' => {
                depth -= 1;
                current.push(c);
            }
            ';' | '{' | '}' if depth <= 0 => {
                if c == ';'
                    && let Some(line) = start
                {
                    out.push(Statement {
                        line,
                        text: std::mem::take(&mut current),
                    });
                }
                current.clear();
                start = None;
                depth = 0;
            }
            _ => current.push(c),
        }
    }
    out.extend(ended);
    if current.trim_end().ends_with(')')
        && let Some(line) = start
    {
        out.push(Statement { line, text: current });
    }
    out
}

/// The first call of a statement that is not a keyword, and its arguments split at the top-level commas.
fn call(statement: &str) -> Option<(&str, Vec<&str>)> {
    let bytes = statement.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            return None;
        }
        let ident_start = |b: u8| b.is_ascii_alphabetic() || b == b'_' || b == b'@';
        if !ident_start(bytes[i]) || (i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_')) {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'@') {
            i += 1;
        }
        let name = &statement[start..i];
        let mut open = i;
        while open < bytes.len() && bytes[open] == b' ' {
            open += 1;
        }
        if open < bytes.len() && bytes[open] == b'(' && !KEYWORDS.contains(&name) {
            return Some((name, arguments(&statement[open + 1..])));
        }
    }
    None
}

/// The arguments of a call whose text starts after its `(`, up to the matching `)`.
fn arguments(text: &str) -> Vec<&str> {
    let mut args = Vec::new();
    let mut depth = 0;
    let mut quote = None;
    let mut escaped = false;
    let mut start = 0;
    for (at, c) in text.char_indices() {
        if let Some(q) = quote {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                c if c == q => quote = None,
                _ => {}
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' if depth > 0 => depth -= 1,
            ')' => {
                args.push(text[start..at].trim());
                break;
            }
            ',' if depth == 0 => {
                args.push(text[start..at].trim());
                start = at + 1;
            }
            _ => {}
        }
    }
    if args.len() == 1 && args[0].is_empty() {
        args.clear();
    }
    args
}

/// The arguments by parameter: positional ones in order, then `.name = value` ones by name, case aside. None when a
/// name is not a parameter.
fn bind<'a>(params: &[&str], args: &[&'a str]) -> Option<Vec<Option<&'a str>>> {
    let mut bound = vec![None; params.len()];
    for (at, arg) in args.iter().enumerate() {
        match arg.strip_prefix('.') {
            Some(named) => {
                let (name, value) = named.split_once('=')?;
                let slot = params.iter().position(|p| p.eq_ignore_ascii_case(name.trim()))?;
                bound[slot] = Some(value.trim());
            }
            None => *bound.get_mut(at)? = Some(*arg),
        }
    }
    Some(bound)
}

/// The value of an optional argument: None when absent; a value that is not a number counts as absent and is reported.
fn optional(arg: Option<&str>, line: usize, report: &mut Report) -> Option<f64> {
    let arg = arg?;
    let value = number(arg);
    if value.is_none() {
        report.change("an argument that is not a number literal is taken as its default", line);
    }
    value
}

fn required(args: &[Option<&str>], range: std::ops::Range<usize>) -> Option<Vec<f64>> {
    args[range].iter().map(|a| a.and_then(number)).collect()
}

fn object(name: &str, args: &[&str], line: usize, report: &mut Report) -> Option<SourceObject> {
    let dynamic = name == "CreateDynamicObject";
    let params: &[&str] = if dynamic {
        &CREATE_DYNAMIC_OBJECT
    } else {
        &CREATE_OBJECT
    };
    let Some(args) = bind(params, args) else {
        report.skip("the call has an argument it does not take", line);
        return None;
    };
    let (Some(model), Some(place)) = (args[0].and_then(integer), required(&args, 1..7)) else {
        report.skip("the model, position or rotation is not a number literal", line);
        return None;
    };
    let mut object = SourceObject {
        line,
        model,
        pos: [place[0], place[1], place[2]],
        rot: [place[3], place[4], place[5]],
        interior: None,
        every_world: true,
        stream_distance: None,
        scale: 1.0,
        collision: true,
        name: None,
    };
    if !dynamic {
        object.stream_distance = optional(args[7], line, report);
        return Some(object);
    }
    let world = optional(args[7], line, report);
    object.every_world = world.is_none_or(|w| w == -1.0);
    if world.is_some_and(|w| w != -1.0 && w != 0.0) {
        report.change(
            "the virtual world is not kept: dlmp.load_map places the whole map in one",
            line,
        );
    }
    object.interior = optional(args[8], line, report).filter(|i| *i != -1.0).map(|i| i as i64);
    if optional(args[9], line, report).is_some_and(|p| p != -1.0) {
        report.change("the object is shown to every player, not to one", line);
    }
    // The streamer's own distance, else the game's draw distance: a map object has one distance for both.
    let draw_distance = optional(args[11], line, report);
    object.stream_distance = optional(args[10], line, report).or(draw_distance);
    if optional(args[12], line, report).is_some_and(|a| a != -1.0) {
        report.change("the streamer area is not kept", line);
    }
    Some(object)
}

fn removal(args: &[&str], line: usize, report: &mut Report) -> Option<SourceRemoval> {
    let Some(args) = bind(&REMOVE_BUILDING, args) else {
        report.skip("the call has an argument it does not take", line);
        return None;
    };
    let (Some(model), Some(place)) = (args[1].and_then(integer), required(&args, 2..6)) else {
        report.skip("the model, position or radius is not a number literal", line);
        return None;
    };
    Some(SourceRemoval {
        line,
        model: (model != -1).then_some(model),
        pos: [place[0], place[1], place[2]],
        radius: place[3],
        interior: None,
        every_world: true,
    })
}
