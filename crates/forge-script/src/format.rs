pub fn format_script(source: &str) -> String {
    let mut output = String::with_capacity(source.len());
    let mut blank_run = 0usize;

    for line in source.lines() {
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            blank_run += 1;
            if blank_run <= 2 {
                output.push('\n');
            }
        } else {
            blank_run = 0;
            output.push_str(trimmed);
            output.push('\n');
        }
    }

    while output.ends_with("\n\n") {
        output.pop();
    }

    if output.is_empty() {
        output.push('\n');
    }

    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    mod format_script {
        use super::*;

        #[rstest]
        #[case::strips_trailing_whitespace(
            "let x = 1;   \nlet y = 2;  \n",
            "let x = 1;\nlet y = 2;\n"
        )]
        #[case::collapses_three_blank_lines_to_two("hello\n\n\n\nworld\n", "hello\n\n\nworld\n")]
        #[case::preserves_meaningful_indentation(
            "fn foo() {\n    let x = 1;\n    x\n}\n",
            "fn foo() {\n    let x = 1;\n    x\n}\n"
        )]
        #[case::ensures_trailing_newline("let x = 1;", "let x = 1;\n")]
        fn normalizes_layout(#[case] input: &str, #[case] expected: &str) {
            assert_eq!(format_script(input), expected);
        }

        #[rstest]
        fn is_idempotent(
            #[values(
                "let x = 1;  \n\n\n\nlet y = 2;\n",
                "hello\nworld",
                "\n\n\n",
                "",
                "  indented\n  code\n"
            )]
            input: &str,
        ) {
            let once = format_script(input);
            assert_eq!(format_script(&once), once);
        }
    }
}
