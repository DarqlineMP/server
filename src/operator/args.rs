/// A cursor over an operator command line: whitespace-separated tokens, then optionally the rest as typed.
///
/// The yielded `&str`s borrow the original line, not the cursor, so a pulled token stays valid after the next `&mut self`
/// call.
pub struct Args<'a> {
    line: &'a str,
    pos: usize,
}

impl<'a> Args<'a> {
    pub fn new(line: &'a str) -> Self {
        Self { line, pos: 0 }
    }

    /// Next raw token, or `None` when the line is exhausted.
    pub fn next_str(&mut self) -> Option<&'a str> {
        let rest = &self.line[self.pos..];
        let token = rest.trim_start();
        if token.is_empty() {
            self.pos = self.line.len();
            return None;
        }
        let len = token.find(char::is_whitespace).unwrap_or(token.len());
        self.pos += rest.len() - token.len() + len;
        Some(&token[..len])
    }

    /// The rest of the line as typed, after the one whitespace character that ends the last token: a free text such as a
    /// password keeps its own spaces.
    pub fn rest(&mut self) -> &'a str {
        let rest = &self.line[self.pos..];
        let skip = rest
            .chars()
            .next()
            .filter(|c| c.is_whitespace())
            .map_or(0, char::len_utf8);
        self.pos = self.line.len();
        &rest[skip..]
    }
}
