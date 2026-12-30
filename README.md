# Fuculus

## Build and run

Use an up-to-date stable Rust (`rustup update stable`). On Ubuntu or Debian you also need:

    sudo apt install build-essential cmake pkg-config libssl-dev libfontconfig-dev libwayland-dev \
      libxkbcommon-dev libxkbcommon-x11-dev libx11-xcb-dev libxcb1-dev libzstd-dev libasound2-dev

It opens the folder you start it in, or the one you pass (`fuculus path/to/folder`). Inside the
editor, use "Open folder" or Ctrl+O to switch:

    cd your-project
    cargo run --release --manifest-path /path/to/fuculus/Cargo.toml

## Language support

| Files | Needs on your PATH | Active when |
|---|---|---|
| Rust | `rust-analyzer` | `Cargo.toml` exists |
| C, C++ | `clangd` | `CMakeLists.txt` exists |
| Python | `pyright-langserver` | always |
| Patina | `patina-lsp` | `Tare.toml` exists |
| JSON, TOML, Bash | nothing | always (error checking only) |

Optional formatters: `rustfmt`, `ruff`, `clang-format`, `taplo`, `jq`, `shfmt`.

## Keys (Cmd works in place of Ctrl on macOS)

| Key | Action |
|---|---|
| Ctrl+P / Ctrl+Shift+P | Go to file / command palette |
| Ctrl+S, Ctrl+W | Save, close tab |
| Ctrl+F | Find in file |
| Ctrl+B | Show or hide the sidebar |
| Ctrl+J | Terminal |
| Ctrl `+` / `-`, or Ctrl+scroll | Zoom |
| Tab | Accept a suggestion |
| Ctrl+. | Quick fix |
| F12 | Go to definition |
| Ctrl+Shift+C / V (in the terminal) | Copy / paste (Cmd+C / V on macOS) |

In the explorer, Ctrl+click selects several files and right-click opens file actions.
Right-click a tab to move it to its own window.

Settings are in `config.toml` ("Open config" in the command palette). For your own commands, see `EXTENSIONS.md`.

Hovering a name shows its docs with a "Go to definition" button. Set `hover_button = false` in `config.toml` for the library's own popup.
