---
title: Shells
description: Which shell opens, how to change it and what works in each one.
---

## Which one opens

- **Windows:** PowerShell 7 if it is installed; otherwise, Windows PowerShell.
- **macOS and Linux:** yours, the one in `$SHELL`.

To use another one, pick it in the settings, under **Shell**, which lists the ones you have installed. It applies to new tabs and panes; the open ones keep theirs.

If yours is not in the list, put it in [`program`](/configuration/#program):

```toml title="config.toml"
[shell]
program = "nu.exe"
```

## What works in each one

| Shell | Blocks and input box | History it reads |
| --- | --- | --- |
| PowerShell 7 and Windows PowerShell | Yes | PSReadLine's |
| Bash and Git Bash | Yes | `~/.bash_history` |
| Zsh | Yes | `~/.zsh_history` |
| cmd, Fish, WSL, Nushell and others | No | — |

Those without blocks work as in any terminal: you type in the shell itself, with its prompt.

In the first three, your setup loads as always (PowerShell profile, `.bashrc`, `.zshrc`), with your aliases and functions. Only the prompt changes: it becomes the header of each block.

:::note
If you open Bash or Zsh with [`args`](/configuration/#args) other than `-i`, `-l` or `--login`, there are no blocks.
:::

## Using your own prompt

If you prefer the one from Starship, Oh My Posh or your own, turn blocks off in the settings (**Command blocks and input box**) or in the file:

```toml title="config.toml"
[shell]
integration = false
```

## Known issues

- **Zsh on Windows (MSYS2):** changing the width of a pane may erase the output of the previous command. It does not happen on macOS or Linux.
