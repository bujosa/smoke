//! Validates SVG path data written as a string literal in `Shape(path: "...")`.
//!
//! A renderer stops drawing at the first malformed token, so a typo removes
//! the rest of the shape without any runtime error. The accepted language is
//! the path grammar that browsers and react-native-svg draw in full:
//!
//! - commands `M L H V C S Q T A Z` and their relative lowercase forms;
//! - a leading moveto (`M` or `m`);
//! - whole argument groups, repeated without restating the command;
//! - numbers with an optional sign, fraction and exponent;
//! - whitespace and at most one comma between two numbers;
//! - arc flags written as a single `0` or `1`.

/// The first problem in a path, as a byte range inside the path text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathError {
    pub start: usize,
    pub end: usize,
    pub message: String,
    pub hint: String,
}

impl PathError {
    fn new(start: usize, end: usize, message: impl Into<String>, hint: impl Into<String>) -> Self {
        Self {
            start,
            end: end.max(start),
            message: message.into(),
            hint: hint.into(),
        }
    }
}

const COMMANDS_HINT: &str =
    "Path commands are M, L, H, V, C, S, Q, T, A and Z, or their lowercase relative forms.";

/// Numbers each command takes per segment, or `None` for any other byte.
fn arity(command: u8) -> Option<usize> {
    match command.to_ascii_uppercase() {
        b'Z' => Some(0),
        b'H' | b'V' => Some(1),
        b'M' | b'L' | b'T' => Some(2),
        b'S' | b'Q' => Some(4),
        b'C' => Some(6),
        b'A' => Some(7),
        _ => None,
    }
}

fn arguments(command: u8) -> &'static str {
    match command.to_ascii_uppercase() {
        b'H' => "x",
        b'V' => "y",
        b'S' => "x2 y2 x y",
        b'Q' => "x1 y1 x y",
        b'C' => "x1 y1 x2 y2 x y",
        b'A' => "rx ry rotation large-arc sweep x y",
        _ => "x y",
    }
}

fn example(command: u8) -> &'static str {
    match command.to_ascii_uppercase() {
        b'H' => "H100",
        b'V' => "V100",
        b'L' => "L100 50",
        b'T' => "T100 50",
        b'S' => "S60 80 100 50",
        b'Q' => "Q50 0 100 50",
        b'C' => "C20 0 80 0 100 50",
        b'A' => "A50 50 0 0 1 100 50",
        _ => "M0 0",
    }
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0C)
}

/// True when the path holds nothing but path whitespace, so it draws nothing.
pub fn is_blank(path: &str) -> bool {
    path.bytes().all(is_space)
}

fn starts_number(byte: u8) -> bool {
    byte.is_ascii_digit() || matches!(byte, b'+' | b'-' | b'.')
}

fn plural(count: usize) -> &'static str {
    if count == 1 {
        "number"
    } else {
        "numbers"
    }
}

/// Checks `path` against the SVG path grammar and reports the first problem.
pub fn validate(path: &str) -> Result<(), PathError> {
    let mut reader = Reader {
        text: path,
        bytes: path.as_bytes(),
        at: 0,
    };
    reader.skip_spaces();
    if reader.peek().is_none() {
        return Err(PathError::new(
            0,
            path.len(),
            "the path is empty",
            r#"Start with a moveto, for example "M0 0H100V100Z"."#,
        ));
    }
    let mut first = true;
    let mut closed = false;
    while let Some(byte) = reader.peek() {
        let start = reader.at;
        let Some(count) = arity(byte) else {
            return Err(reader.unexpected(first, closed));
        };
        if first && !matches!(byte, b'M' | b'm') {
            return Err(PathError::new(
                start,
                start + 1,
                format!("a path must start with M or m, found '{}'", byte as char),
                format!(
                    r#"Move to the first point before drawing, for example "M0 0{}"."#,
                    if count == 0 {
                        "H100V100Z"
                    } else {
                        example(byte)
                    }
                ),
            ));
        }
        first = false;
        reader.at += 1;
        reader.skip_spaces();
        closed = count == 0;
        if closed {
            continue;
        }
        // One group is required. More groups repeat the command.
        let mut group = start;
        let mut repeated = false;
        loop {
            reader.group(byte, count, group, repeated)?;
            let comma = reader.skip_separator()?;
            if reader.peek().is_some_and(starts_number) {
                group = reader.at;
                repeated = true;
                continue;
            }
            if let Some(comma) = comma {
                return Err(PathError::new(
                    comma,
                    comma + 1,
                    "a comma must be followed by a number",
                    "Remove the comma: commas only separate two numbers.",
                ));
            }
            break;
        }
    }
    Ok(())
}

struct Reader<'a> {
    text: &'a str,
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn skip_spaces(&mut self) {
        while self.peek().is_some_and(is_space) {
            self.at += 1;
        }
    }

    /// Skips the separator between two numbers and returns the position of its comma.
    fn skip_separator(&mut self) -> Result<Option<usize>, PathError> {
        self.skip_spaces();
        if self.peek() != Some(b',') {
            return Ok(None);
        }
        let comma = self.at;
        self.at += 1;
        self.skip_spaces();
        if self.peek() == Some(b',') {
            return Err(PathError::new(
                self.at,
                self.at + 1,
                "only one comma can separate two numbers",
                "Remove the extra comma.",
            ));
        }
        Ok(Some(comma))
    }

    /// Reads the `count` numbers of one segment. `group` is where the segment starts.
    fn group(
        &mut self,
        command: u8,
        count: usize,
        group: usize,
        repeated: bool,
    ) -> Result<(), PathError> {
        let arc = command.eq_ignore_ascii_case(&b'A');
        let mut end = self.at;
        for index in 0..count {
            if index > 0 {
                self.skip_separator()?;
            }
            let Some(byte) = self.peek().filter(|b| starts_number(*b)) else {
                if self.peek().is_some_and(|b| arity(b).is_none()) {
                    return Err(self.unexpected(false, false));
                }
                return Err(self.incomplete(command, count, index, group, end, repeated));
            };
            if arc && matches!(index, 3 | 4) {
                if !matches!(byte, b'0' | b'1') {
                    // "0.5" read as the flag 0 and then ".5": report it whole.
                    let glued = index == 4 && byte == b'.' && end == self.at;
                    let start = self.at - usize::from(glued);
                    let found = &self.text[start..self.at + self.number_text().len()];
                    return Err(PathError::new(
                        start,
                        start + found.len(),
                        format!("an arc flag must be 0 or 1, found '{found}'"),
                        format!(
                            "In A {}, large-arc and sweep are single digits: 0 or 1.",
                            arguments(command)
                        ),
                    ));
                }
                self.at += 1;
            } else {
                self.number()?;
            }
            end = self.at;
        }
        Ok(())
    }

    fn incomplete(
        &self,
        command: u8,
        count: usize,
        found: usize,
        group: usize,
        end: usize,
        repeated: bool,
    ) -> PathError {
        let name = command as char;
        let message = match (repeated, found) {
            (false, 0) => format!("'{name}' needs {count} {}, found none", plural(count)),
            (false, _) => format!(
                "'{name}' needs {count} {} per segment, found {found}",
                plural(count)
            ),
            (true, _) => format!(
                "'{name}' repeats in groups of {count} {}, found {found} extra",
                plural(count)
            ),
        };
        PathError::new(
            group,
            end.max(group + 1),
            message,
            format!(
                "Write {name} {}, for example \"{}\".",
                arguments(command),
                if matches!(command, b'M' | b'm') {
                    "M0 0"
                } else {
                    example(command)
                }
            ),
        )
    }

    /// The run of number characters at the cursor, for error messages.
    fn number_text(&self) -> &str {
        let rest = &self.bytes[self.at..];
        let len = rest
            .iter()
            .position(|b| !starts_number(*b))
            .unwrap_or(rest.len());
        &self.text[self.at..self.at + len]
    }

    fn digits(&mut self) -> usize {
        let start = self.at;
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.at += 1;
        }
        self.at - start
    }

    /// `sign? (digits ('.' digits)? | '.' digits) ([eE] sign? digits)?`
    fn number(&mut self) -> Result<(), PathError> {
        let start = self.at;
        if matches!(self.peek(), Some(b'+' | b'-')) {
            self.at += 1;
        }
        let whole = self.digits();
        let mut fraction = 0;
        let dot = self.peek() == Some(b'.');
        if dot {
            self.at += 1;
            fraction = self.digits();
        }
        if whole == 0 && fraction == 0 {
            let (message, hint) = if dot {
                (
                    "a decimal point needs a digit",
                    "Write the digits, for example 0.5.",
                )
            } else {
                (
                    "a sign must be followed by a number",
                    "Write the digits after the sign, for example -5.",
                )
            };
            return Err(PathError::new(start, self.at, message, hint));
        }
        if dot && fraction == 0 {
            return Err(PathError::new(
                start,
                self.at,
                "a decimal point needs a digit after it",
                format!("Write {0} or {0}.0.", &self.text[start..self.at - 1]),
            ));
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if self.digits() == 0 {
                return Err(PathError::new(
                    start,
                    self.at,
                    "an exponent needs digits",
                    "Write the power of ten after e, for example 1e3.",
                ));
            }
        }
        let text = &self.text[start..self.at];
        let finite = text
            .parse::<f64>()
            .is_ok_and(|value| value.abs() <= f64::from(f32::MAX));
        if !finite {
            return Err(PathError::new(
                start,
                self.at,
                format!("the number {text} is too large to draw"),
                "Keep coordinates within the Scene width and height.",
            ));
        }
        Ok(())
    }

    /// Describes a byte that is neither a command nor part of a number.
    fn unexpected(&self, first: bool, closed: bool) -> PathError {
        let start = self.at;
        let found = self.text[start..].chars().next().unwrap_or(' ');
        let end = start + found.len_utf8();
        if found.is_ascii() && starts_number(found as u8) {
            let end = start + self.number_text().len();
            return if first {
                PathError::new(
                    start,
                    end,
                    "a path must start with M or m, found a number",
                    format!(
                        r#"Move to the first point, for example "M{}"."#,
                        self.number_text()
                    ),
                )
            } else if closed {
                PathError::new(
                    start,
                    end,
                    "Z closes the shape and takes no numbers",
                    "Start the next shape with M or m.",
                )
            } else {
                PathError::new(start, end, "expected a path command", COMMANDS_HINT)
            };
        }
        match found {
            ',' => PathError::new(
                start,
                end,
                "a comma can only separate two numbers",
                "Remove the comma.",
            ),
            '\u{2212}' | '\u{2013}' | '\u{2014}' => PathError::new(
                start,
                end,
                format!("'{found}' is not a minus sign"),
                "Use the keyboard hyphen '-' for negative numbers.",
            ),
            _ if found.is_ascii_alphabetic() => PathError::new(
                start,
                end,
                format!("unknown path command '{found}'"),
                COMMANDS_HINT,
            ),
            _ => PathError::new(
                start,
                end,
                format!("unexpected character '{}'", found.escape_default()),
                "A path contains only commands, numbers, spaces and commas.",
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(path: &str) -> PathError {
        validate(path).expect_err(path)
    }

    #[test]
    fn accepts_every_command_and_number_form() {
        for path in [
            "M0 0",
            "m0 0",
            "  M0 0  ",
            "M0 0H100V100H0Z",
            "M0,0L10,10",
            "M0 0 L 10 10 20 20 30 30",
            "M10-20L-30-40",
            "M.5.5L1.5.5",
            "M+1 +2l-.5 .25",
            "M1e2 1E-2L1.5e+3 0",
            "M0 0C10 10 20 20 30 30S40 40 50 50",
            "M0 0c10 10 20 20 30 30 40 40 50 50 60 60",
            "M0 0Q10 10 20 20T30 30t5 5",
            "M0 0q1 1 2 2 3 3 4 4",
            "M410 216a118 118 0 1 0 236 0a118 118 0 1 0 -236 0",
            "M0 0A5 5 0 0110 10",
            "M0 0a5,5,0,1,0,10,10",
            "M0 0a5 5 0 1 0 10 10 5 5 0 0 1 20 20",
            "M0 0ZM10 10zm5 5Z",
            "M0 0 10 10 20 20",
            "M0\n0\tL10\r\n10",
            "M0 0Zz",
        ] {
            assert_eq!(validate(path), Ok(()), "{path}");
        }
    }

    #[test]
    fn requires_a_leading_moveto() {
        assert_eq!(error("").message, "the path is empty");
        assert_eq!(error(" \n ").message, "the path is empty");
        let e = error("L10 10");
        assert_eq!(e.message, "a path must start with M or m, found 'L'");
        assert_eq!((e.start, e.end), (0, 1));
        assert_eq!(
            error(" 10 10L5 5").message,
            "a path must start with M or m, found a number"
        );
        assert_eq!(
            error("Z").message,
            "a path must start with M or m, found 'Z'"
        );
    }

    #[test]
    fn rejects_unknown_commands_and_characters() {
        let e = error("M0 0X10 10");
        assert_eq!(e.message, "unknown path command 'X'");
        assert_eq!((e.start, e.end), (4, 5));
        assert_eq!(error("M0 0;").message, "unexpected character ';'");
        assert_eq!(error("M0 0L10px 5").message, "unknown path command 'p'");
        let e = error("M0 0L\u{2212}5 5");
        assert_eq!(e.message, "'\u{2212}' is not a minus sign");
        assert_eq!((e.start, e.end), (5, 8));
    }

    #[test]
    fn checks_the_numbers_of_each_command() {
        let e = error("M0 0L10");
        assert_eq!(e.message, "'L' needs 2 numbers per segment, found 1");
        assert_eq!((e.start, e.end), (4, 7));
        let e = error("M0 0LZ");
        assert_eq!(e.message, "'L' needs 2 numbers, found none");
        assert_eq!((e.start, e.end), (4, 5));
        assert_eq!(
            error("M0").message,
            "'M' needs 2 numbers per segment, found 1"
        );
        assert_eq!(error("M0 0H").message, "'H' needs 1 number, found none");
        assert_eq!(
            error("M0 0C1 2 3 4 5Z").message,
            "'C' needs 6 numbers per segment, found 5"
        );
        assert_eq!(
            error("M0 0Q1 2 3").message,
            "'Q' needs 4 numbers per segment, found 3"
        );
        let e = error("M0 0L10 10 20");
        assert_eq!(
            e.message,
            "'L' repeats in groups of 2 numbers, found 1 extra"
        );
        assert_eq!((e.start, e.end), (11, 13));
        assert_eq!(
            error("M0 0 5").message,
            "'M' repeats in groups of 2 numbers, found 1 extra"
        );
        assert_eq!(
            error("M0 0Z10 10").message,
            "Z closes the shape and takes no numbers"
        );
    }

    #[test]
    fn checks_number_spelling() {
        assert_eq!(
            error("M5. 0").message,
            "a decimal point needs a digit after it"
        );
        assert_eq!(error("M. 0").message, "a decimal point needs a digit");
        assert_eq!(error("M- 0").message, "a sign must be followed by a number");
        assert_eq!(
            error("M--5 0").message,
            "a sign must be followed by a number"
        );
        assert_eq!(error("M1e 0").message, "an exponent needs digits");
        assert_eq!(error("M1e+ 0").message, "an exponent needs digits");
        assert_eq!(
            error("M1e99 0").message,
            "the number 1e99 is too large to draw"
        );
    }

    #[test]
    fn checks_separators() {
        let e = error("M0,,0");
        assert_eq!(e.message, "only one comma can separate two numbers");
        assert_eq!((e.start, e.end), (3, 4));
        assert_eq!(
            error("M,0 0").message,
            "a comma can only separate two numbers"
        );
        assert_eq!(
            error(",M0 0").message,
            "a comma can only separate two numbers"
        );
        let e = error("M0 0,L5 5");
        assert_eq!(e.message, "a comma must be followed by a number");
        assert_eq!((e.start, e.end), (4, 5));
        assert_eq!(
            error("M0 0,").message,
            "a comma must be followed by a number"
        );
        assert_eq!(
            error("M0 0Z,M1 1").message,
            "a comma can only separate two numbers"
        );
    }

    #[test]
    fn checks_arc_flags() {
        let e = error("M0 0A5 5 0 2 0 10 10");
        assert_eq!(e.message, "an arc flag must be 0 or 1, found '2'");
        assert_eq!((e.start, e.end), (11, 12));
        assert_eq!(
            error("M0 0a5 5 0 1 -1 10 10").message,
            "an arc flag must be 0 or 1, found '-1'"
        );
        assert_eq!(
            error("M0 0a5 5 0 0.5 1 10 10").message,
            "an arc flag must be 0 or 1, found '0.5'"
        );
        assert_eq!(
            error("M0 0a5 5 0 1 0 10").message,
            "'a' needs 7 numbers per segment, found 6"
        );
    }
}
