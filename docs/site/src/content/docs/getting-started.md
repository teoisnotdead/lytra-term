---
title: Getting started
description: The Lytra Term window, what to try first and how to install it.
---

## The window

![A split window: the file explorer on the left and two panes, the right one active.](../../assets/panes.png)

- **At the top**, the tabs. `+` opens another one in the same folder, and the gear opens the [settings](/configuration/).
- **At the bottom**, the input box, where you type commands. Above it you see the folder and the git branch.
- **On the left**, the file explorer, which `Ctrl+Shift+B` opens and closes.

Rest the pointer on any button to see what it does and its shortcut.

## What to try first

1. Type a command and press `Enter`. Its output stays in a block, with the folder and how long it took.
2. Press `↑` to see the history, and keep typing to filter it.
3. Press `Ctrl+Shift+D` to split the tab in two.
4. Press `Ctrl+,` and pick a [theme](/themes/).

## This documentation

It comes inside Lytra Term: the **Documentation** button in the settings opens it, it works without internet, and it always matches the version you have. It stops responding when you close the window you opened it from; to see it again, press the button once more.

## Installing it on another computer

There are no published versions to download yet. On Windows, copying and opening the installer, `lytra-term_*-setup.exe`, is enough: it asks for no administrator rights, and adds Lytra Term to the Start menu and to Explorer's menu.

:::caution
If Lytra Term is open, the installer says so and, once you accept, closes all its windows along with whatever they are running.
:::

On macOS and Linux you have to build it, for now.

### Building from the code

You need [Rust](https://rustup.rs) 1.88 or later:

```sh
cargo run --release
```

The Windows installer carries this documentation inside, so creating it also takes Node 22.23 or later and [pnpm](https://pnpm.io):

```sh
cargo install cargo-packager --locked   # only the first time
cargo installer                         # leaves it in target/release
```
