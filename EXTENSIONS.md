# Extensions

Put a `.toml` file in the `extensions` folder next to `config.toml`. It appears in the command palette.

    name = "Cargo test"
    command = "cargo test"

With `replace = true`, the command reads the current file on stdin and its output replaces it:

    name = "Sort lines"
    command = "sort"
    replace = true

`{file}` in a command stands for the current file's path. Extensions run with your permissions, so only add ones you trust.
