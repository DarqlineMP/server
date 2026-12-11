//! Lua 5.4 pattern matching (`lstrlib.c` of Lua 5.4.7) that checks the resource time limit while it works. Lua's own
//! matcher runs in C, where the VM's instruction hook never fires, so one backtracking pattern could hold the server for
//! hours. The matcher and the plain search follow Lua's code step by step, so results and pattern errors are the same.

/// Lua's limit on the recursion of `match` (`MAXCCALLS`): deeper raises "pattern too complex".
const MAX_DEPTH: u32 = 200;
/// `LUA_MAXCAPTURES`.
const MAX_CAPTURES: usize = 32;
/// Work between two checks of the time limit, in steps of the matcher (about a byte compared each).
const CHECK_EVERY: u64 = 4096;
const ESC: u8 = b'%';
const SPECIALS: &[u8] = b"^$*+?.([%-";

/// Why a search stopped without an answer.
#[derive(Debug, PartialEq)]
pub(crate) enum Stop {
    /// A malformed pattern or a bad capture, with Lua's message.
    Pattern(String),
    /// The time limit ran out.
    Expired,
}

/// A capture of a successful match.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Capture {
    /// Bytes `start..end` of the subject.
    Text(usize, usize),
    /// A position capture `()`: the 1-based position.
    Position(usize),
    /// A capture still open when the pattern ended, such as `(a`: an error once it is used.
    Unfinished,
}

/// A successful match: bytes `start..end` of the subject, and its captures (none when the pattern has no captures).
#[derive(Debug, PartialEq)]
pub(crate) struct Found {
    pub start: usize,
    pub end: usize,
    pub captures: Vec<Capture>,
}

/// Whether `pattern` holds none of the characters that make a pattern of a plain string: `string.find` then searches
/// for it as plain text.
pub(crate) fn is_plain(pattern: &[u8]) -> bool {
    !pattern.iter().any(|c| SPECIALS.contains(c))
}

/// The first byte offset at or after `init` where `needle` occurs in `haystack`.
pub(crate) fn find_plain(
    haystack: &[u8],
    needle: &[u8],
    init: usize,
    expired: &dyn Fn() -> bool,
) -> Result<Option<usize>, Stop> {
    if needle.is_empty() {
        return Ok(Some(init));
    }
    if needle.len() > haystack.len() - init {
        return Ok(None);
    }
    let mut meter = Meter::new(expired);
    for at in init..=haystack.len() - needle.len() {
        meter.step(1)?;
        if haystack[at] == needle[0] {
            meter.step(needle.len() as u64 / 16)?;
            if haystack[at..at + needle.len()] == *needle {
                return Ok(Some(at));
            }
        }
    }
    Ok(None)
}

/// Searches `subject` for `pattern` from byte `init` (`init <= subject.len()`), as `string.find`, `string.match`,
/// `string.gmatch` and `string.gsub` do. With `anchor`, a pattern that starts with `^` matches only at `init`; without
/// it, `^` is an ordinary character, as in `gmatch`. A match that ends at `skip_end` is passed over, as `gmatch` and
/// `gsub` pass over an empty match right after the previous one.
pub(crate) fn find(
    subject: &[u8],
    pattern: &[u8],
    init: usize,
    anchor: bool,
    skip_end: Option<usize>,
    expired: &dyn Fn() -> bool,
) -> Result<Option<Found>, Stop> {
    let anchored = anchor && pattern.first() == Some(&b'^');
    let pattern = if anchored { &pattern[1..] } else { pattern };
    let mut state = State {
        src: subject,
        pat: pattern,
        depth: MAX_DEPTH,
        level: 0,
        captures: [Slot {
            init: 0,
            len: Len::Unfinished,
        }; MAX_CAPTURES],
        meter: Meter::new(expired),
    };
    let mut start = init;
    loop {
        state.level = 0;
        if let Some(end) = state.do_match(start, 0)?
            && Some(end) != skip_end
        {
            let captures = state.captures[..state.level]
                .iter()
                .map(|slot| match slot.len {
                    Len::Unfinished => Capture::Unfinished,
                    Len::Position => Capture::Position(slot.init + 1),
                    Len::Text(len) => Capture::Text(slot.init, slot.init + len),
                })
                .collect();
            return Ok(Some(Found { start, end, captures }));
        }
        if anchored || start >= subject.len() {
            return Ok(None);
        }
        start += 1;
    }
}

struct Meter<'a> {
    budget: u64,
    expired: &'a dyn Fn() -> bool,
}

impl<'a> Meter<'a> {
    fn new(expired: &'a dyn Fn() -> bool) -> Self {
        Self {
            budget: CHECK_EVERY,
            expired,
        }
    }

    fn step(&mut self, cost: u64) -> Result<(), Stop> {
        match self.budget.checked_sub(cost) {
            Some(left) if left > 0 => self.budget = left,
            _ => {
                self.budget = CHECK_EVERY;
                if (self.expired)() {
                    return Err(Stop::Expired);
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Len {
    Unfinished,
    Position,
    Text(usize),
}

#[derive(Clone, Copy)]
struct Slot {
    init: usize,
    len: Len,
}

struct State<'a> {
    src: &'a [u8],
    pat: &'a [u8],
    depth: u32,
    level: usize,
    captures: [Slot; MAX_CAPTURES],
    meter: Meter<'a>,
}

fn error<T>(message: &str) -> Result<T, Stop> {
    Err(Stop::Pattern(message.to_string()))
}

/// `match_class`: the classes of the C locale, which the server never changes.
fn match_class(c: u8, class: u8) -> bool {
    let res = match class.to_ascii_lowercase() {
        b'a' => c.is_ascii_alphabetic(),
        b'c' => c.is_ascii_control(),
        b'd' => c.is_ascii_digit(),
        b'g' => c.is_ascii_graphic(),
        b'l' => c.is_ascii_lowercase(),
        b'p' => c.is_ascii_punctuation(),
        // C's isspace also takes the vertical tab, which is_ascii_whitespace does not.
        b's' => c == b' ' || (b'\t'..=b'\r').contains(&c),
        b'u' => c.is_ascii_uppercase(),
        b'w' => c.is_ascii_alphanumeric(),
        b'x' => c.is_ascii_hexdigit(),
        b'z' => c == 0,
        _ => return class == c,
    };
    if class.is_ascii_lowercase() { res } else { !res }
}

impl State<'_> {
    // Lua reads the NUL that ends its strings in a few places; these read it past the end too.
    fn p(&self, at: usize) -> u8 {
        self.pat.get(at).copied().unwrap_or(0)
    }

    fn s(&self, at: usize) -> u8 {
        self.src.get(at).copied().unwrap_or(0)
    }

    fn class_end(&mut self, p: usize) -> Result<usize, Stop> {
        let start = p;
        let mut p = p;
        let c = self.p(p);
        p += 1;
        match c {
            ESC => {
                if p == self.pat.len() {
                    return error("malformed pattern (ends with '%')");
                }
                Ok(p + 1)
            }
            b'[' => {
                if self.p(p) == b'^' {
                    p += 1;
                }
                loop {
                    if p == self.pat.len() {
                        return error("malformed pattern (missing ']')");
                    }
                    let c = self.pat[p];
                    p += 1;
                    if c == ESC && p < self.pat.len() {
                        p += 1;
                    }
                    if self.p(p) == b']' {
                        break;
                    }
                }
                self.meter.step((p - start) as u64)?;
                Ok(p + 1)
            }
            _ => Ok(p),
        }
    }

    /// `p` is at the `[` of the class and `ec` at its `]`. A class can be as long as the pattern, so its length counts as
    /// work.
    fn match_bracket_class(&mut self, c: u8, p: usize, ec: usize) -> Result<bool, Stop> {
        self.meter.step((ec - p) as u64)?;
        let mut p = p;
        let mut sig = true;
        if self.p(p + 1) == b'^' {
            sig = false;
            p += 1;
        }
        loop {
            p += 1;
            if p >= ec {
                break;
            }
            if self.p(p) == ESC {
                p += 1;
                if match_class(c, self.p(p)) {
                    return Ok(sig);
                }
            } else if self.p(p + 1) == b'-' && p + 2 < ec {
                p += 2;
                if self.p(p - 2) <= c && c <= self.p(p) {
                    return Ok(sig);
                }
            } else if self.p(p) == c {
                return Ok(sig);
            }
        }
        Ok(!sig)
    }

    fn single_match(&mut self, s: usize, p: usize, ep: usize) -> Result<bool, Stop> {
        if s >= self.src.len() {
            return Ok(false);
        }
        let c = self.src[s];
        Ok(match self.p(p) {
            b'.' => true,
            ESC => match_class(c, self.p(p + 1)),
            b'[' => self.match_bracket_class(c, p, ep - 1)?,
            pc => pc == c,
        })
    }

    fn match_balance(&mut self, s: usize, p: usize) -> Result<Option<usize>, Stop> {
        if p + 1 >= self.pat.len() {
            return error("malformed pattern (missing arguments to '%b')");
        }
        if self.s(s) != self.pat[p] {
            return Ok(None);
        }
        let (open, close) = (self.pat[p], self.pat[p + 1]);
        let mut depth = 1;
        let mut s = s;
        loop {
            s += 1;
            if s >= self.src.len() {
                return Ok(None);
            }
            self.meter.step(1)?;
            let c = self.src[s];
            if c == close {
                depth -= 1;
                if depth == 0 {
                    return Ok(Some(s + 1));
                }
            } else if c == open {
                depth += 1;
            }
        }
    }

    fn max_expand(&mut self, s: usize, p: usize, ep: usize) -> Result<Option<usize>, Stop> {
        let mut i = 0;
        while self.single_match(s + i, p, ep)? {
            self.meter.step(1)?;
            i += 1;
        }
        loop {
            if let Some(res) = self.do_match(s + i, ep + 1)? {
                return Ok(Some(res));
            }
            if i == 0 {
                return Ok(None);
            }
            i -= 1;
        }
    }

    fn min_expand(&mut self, s: usize, p: usize, ep: usize) -> Result<Option<usize>, Stop> {
        let mut s = s;
        loop {
            if let Some(res) = self.do_match(s, ep + 1)? {
                return Ok(Some(res));
            }
            if !self.single_match(s, p, ep)? {
                return Ok(None);
            }
            s += 1;
        }
    }

    fn start_capture(&mut self, s: usize, p: usize, len: Len) -> Result<Option<usize>, Stop> {
        if self.level >= MAX_CAPTURES {
            return error("too many captures");
        }
        self.captures[self.level] = Slot { init: s, len };
        self.level += 1;
        let res = self.do_match(s, p)?;
        if res.is_none() {
            self.level -= 1;
        }
        Ok(res)
    }

    fn end_capture(&mut self, s: usize, p: usize) -> Result<Option<usize>, Stop> {
        let Some(l) = (0..self.level)
            .rev()
            .find(|&l| matches!(self.captures[l].len, Len::Unfinished))
        else {
            return error("invalid pattern capture");
        };
        self.captures[l].len = Len::Text(s - self.captures[l].init);
        let res = self.do_match(s, p)?;
        if res.is_none() {
            self.captures[l].len = Len::Unfinished;
        }
        Ok(res)
    }

    fn match_capture(&mut self, s: usize, digit: u8) -> Result<Option<usize>, Stop> {
        let l = i32::from(digit) - i32::from(b'1');
        let slot = usize::try_from(l)
            .ok()
            .filter(|&l| l < self.level)
            .map(|l| self.captures[l]);
        let len = match slot.map(|slot| slot.len) {
            None | Some(Len::Unfinished) => {
                return Err(Stop::Pattern(format!("invalid capture index %{}", l + 1)));
            }
            // A position has no text: Lua compares a length of (size_t)-2, which never fits.
            Some(Len::Position) => return Ok(None),
            Some(Len::Text(len)) => len,
        };
        let init = slot.map_or(0, |slot| slot.init);
        self.meter.step(len as u64 / 16)?;
        if self.src.len() - s >= len && self.src[init..init + len] == self.src[s..s + len] {
            Ok(Some(s + len))
        } else {
            Ok(None)
        }
    }

    fn do_match(&mut self, s: usize, p: usize) -> Result<Option<usize>, Stop> {
        if self.depth == 0 {
            return error("pattern too complex");
        }
        self.depth -= 1;
        let res = self.match_here(s, p);
        self.depth += 1;
        res
    }

    fn match_here(&mut self, s: usize, p: usize) -> Result<Option<usize>, Stop> {
        let (mut s, mut p) = (s, p);
        loop {
            self.meter.step(1)?;
            if p == self.pat.len() {
                return Ok(Some(s));
            }
            match self.p(p) {
                b'(' => {
                    return if self.p(p + 1) == b')' {
                        self.start_capture(s, p + 2, Len::Position)
                    } else {
                        self.start_capture(s, p + 1, Len::Unfinished)
                    };
                }
                b')' => return self.end_capture(s, p + 1),
                b'$' if p + 1 == self.pat.len() => return Ok((s == self.src.len()).then_some(s)),
                ESC if self.p(p + 1) == b'b' => match self.match_balance(s, p + 2)? {
                    Some(next) => {
                        s = next;
                        p += 4;
                    }
                    None => return Ok(None),
                },
                ESC if self.p(p + 1) == b'f' => {
                    p += 2;
                    if self.p(p) != b'[' {
                        return error("missing '[' after '%f' in pattern");
                    }
                    let ep = self.class_end(p)?;
                    let previous = if s == 0 { 0 } else { self.src[s - 1] };
                    let current = self.s(s);
                    if !self.match_bracket_class(previous, p, ep - 1)?
                        && self.match_bracket_class(current, p, ep - 1)?
                    {
                        p = ep;
                    } else {
                        return Ok(None);
                    }
                }
                ESC if self.p(p + 1).is_ascii_digit() => match self.match_capture(s, self.p(p + 1))? {
                    Some(next) => {
                        s = next;
                        p += 2;
                    }
                    None => return Ok(None),
                },
                _ => {
                    let ep = self.class_end(p)?;
                    let suffix = self.p(ep);
                    if !self.single_match(s, p, ep)? {
                        if matches!(suffix, b'*' | b'?' | b'-') {
                            p = ep + 1;
                            continue;
                        }
                        return Ok(None);
                    }
                    match suffix {
                        b'?' => {
                            if let Some(res) = self.do_match(s + 1, ep + 1)? {
                                return Ok(Some(res));
                            }
                            p = ep + 1;
                        }
                        b'+' => return self.max_expand(s + 1, p, ep),
                        b'*' => return self.max_expand(s, p, ep),
                        b'-' => return self.min_expand(s, p, ep),
                        _ => {
                            s += 1;
                            p = ep;
                        }
                    }
                }
            }
        }
    }
}
