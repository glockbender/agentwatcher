//! A command line given as one string — as Windows keeps it for a process — read as the list of
//! arguments the program itself would see.
//!
//! The rules are those of the Microsoft C runtime since Visual C++ 2008, which Rust's own
//! `std::env::args` follows too. The first argument is the program and is read by a rule of its
//! own: quotes group, nothing escapes. After it, spaces and tabs separate; `"` starts and ends a
//! quoted run; backslashes are literal except before a `"`, where each pair is one backslash and
//! an odd one makes the `"` literal; inside a quoted run `""` is one literal `"`.

/// The arguments of `line`, the program first. An empty line has none.
pub fn command_line_arguments(line: &str) -> Vec<String> {
    let mut characters = line.chars().peekable();
    let mut arguments = Vec::new();

    // The program: up to the first space or tab, or inside quotes up to the closing one.
    let mut program = String::new();
    let mut quoted = false;
    for character in characters.by_ref() {
        match character {
            '"' => quoted = !quoted,
            ' ' | '\t' if !quoted => break,
            _ => program.push(character),
        }
    }
    if line.is_empty() {
        return arguments;
    }
    arguments.push(program);

    loop {
        while characters.next_if(|c| *c == ' ' || *c == '\t').is_some() {}
        if characters.peek().is_none() {
            return arguments;
        }
        let mut argument = String::new();
        let mut quoted = false;
        while let Some(character) = characters.next() {
            match character {
                ' ' | '\t' if !quoted => break,
                '\\' => {
                    let mut count = 1;
                    while characters.next_if_eq(&'\\').is_some() {
                        count += 1;
                    }
                    if characters.peek() == Some(&'"') {
                        argument.extend(std::iter::repeat_n('\\', count / 2));
                        if count % 2 == 1 {
                            characters.next();
                            argument.push('"');
                        }
                    } else {
                        argument.extend(std::iter::repeat_n('\\', count));
                    }
                }
                '"' if quoted && characters.peek() == Some(&'"') => {
                    characters.next();
                    argument.push('"');
                }
                '"' => quoted = !quoted,
                _ => argument.push(character),
            }
        }
        arguments.push(argument);
    }
}
