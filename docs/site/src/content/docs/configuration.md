---
title: Configuration
description: Every setting of Lytra Term, with its values and an example of each.
---

Almost everything can be changed in the settings tab: press the gear or `Ctrl+,`.

![The settings tab. An arrow marks the settings that are not at their default.](../../assets/settings.png)

Every change applies right away. An arrow ↺ marks what you have changed and puts it back to its default; **Reset all** does so with everything, after asking.

## The file

Settings are kept in `config.toml`. The **Open config.toml** button opens it, and if there is none it creates one with every setting explained.

| System | Where it is |
| --- | --- |
| Windows | `%APPDATA%\lytra-term\config.toml` |
| macOS | `~/Library/Application Support/lytra-term/config.toml` |
| Linux | `~/.config/lytra-term/config.toml` |

The file is divided into sections, with their name in brackets, and each setting goes on a line of its section. Write only the ones you want to change:

```toml title="config.toml"
[font]
family = "Cascadia Mono"
size = 12

[window]
opacity = 90
```

Save it and it applies. There are two exceptions: the settings in `[shell]` and `lines` apply to the tabs you open afterwards, and `backend` applies when you open Lytra Term again.

:::tip[If something is misspelled]
The window tells which line the error is on and keeps the settings it had. If it was already wrong when Lytra Term opened, it starts with the defaults. Your file is not touched.
:::

## `[theme]`

### `preset`

The theme, by name: a built-in one (`dark`, `lytra`, `light`, `ember`) or one of yours.

| Default | Values | In the settings |
| --- | --- | --- |
| `"dark"` | The name of a theme | Theme |

```toml title="config.toml"
[theme]
preset = "lytra"
```

In this section you can also change single colors of the theme: they are in [Themes](/themes/#the-colors).

## `[font]`

### `family`

The font of the text. Hack comes with Lytra Term; any other has to be installed and be monospaced.

| Default | Values | In the settings |
| --- | --- | --- |
| `"Hack"` | The name of a font | Font |

```toml title="config.toml"
[font]
family = "Consolas"
```

### `size`

The size of the text, in points. The settings tab shows it in pixels: 9.75 points are 13 pixels.

| Default | Values | In the settings |
| --- | --- | --- |
| `9.75` | 6 to 48 | Font size |

```toml title="config.toml"
[font]
size = 12
```

`Ctrl` and the mouse wheel change it too. That size is remembered for the next windows until you reset it with `Ctrl+0` or change this setting.

## `[window]`

### `padding`

The space around the text of the terminal, in pixels.

| Default | Values | In the settings |
| --- | --- | --- |
| `16.0` | 0 or more | Margin |

```toml title="config.toml"
[window]
padding = 8
```

### `width`

The width of the window when it opens, in pixels. It does not change the ones already open.

| Default | Values | In the settings |
| --- | --- | --- |
| `1000` | A whole number | Size |

```toml title="config.toml"
[window]
width = 1200
height = 800
```

### `height`

The height of the window when it opens, in pixels.

| Default | Values | In the settings |
| --- | --- | --- |
| `640` | A whole number | Size |

### `opacity`

How solid the background is, as a percentage. Below 100 you see what is behind the window; the text stays sharp.

| Default | Values | In the settings |
| --- | --- | --- |
| `100` | 0 to 100 | Background opacity |

```toml title="config.toml"
[window]
opacity = 85
```

It only works with `backend = "cpu"`, which is the default.

### `inactive_dim`

How much darker the panes you are not using look when you split a tab, as a percentage. With 0 they all look the same.

| Default | Values | In the settings |
| --- | --- | --- |
| `20` | 0 to 100 | Darken inactive panes |

```toml title="config.toml"
[window]
inactive_dim = 10
```

## `[scrollback]`

### `lines`

How many lines are kept above the screen, in each terminal. Applies to new tabs.

| Default | Values | In the settings |
| --- | --- | --- |
| `10000` | A whole number | History |

```toml title="config.toml"
[scrollback]
lines = 50000
```

### `wheel_lines`

How many lines each step of the mouse wheel moves.

| Default | Values | In the settings |
| --- | --- | --- |
| `3` | A whole number | Mouse wheel |

```toml title="config.toml"
[scrollback]
wheel_lines = 5
```

## `[shell]`

All four apply to new tabs and panes. More in [Shells](/shells/).

### `program`

The shell to open: its name, or its path if it is not in the `PATH`.

| Default | Values | In the settings |
| --- | --- | --- |
| [Your system's](/shells/#which-one-opens) | A program | Shell |

```toml title="config.toml"
[shell]
program = "C:/Program Files/Git/bin/bash.exe"
```

### `args`

The arguments `program` is opened with. Without `program` they do nothing.

| Default | Values | In the settings |
| --- | --- | --- |
| `[]` | A list of texts | Only in the file |

```toml title="config.toml"
[shell]
program = "pwsh.exe"
args = ["-NoLogo"]
```

### `working_directory`

The folder of the first tab. The others open in the folder of the terminal you are in.

| Default | Values | In the settings |
| --- | --- | --- |
| Your home folder | A folder | Starting folder |

```toml title="config.toml"
[shell]
working_directory = 'C:\Users\me\projects'
```

:::tip
Write Windows paths in single quotes, as here, and you can paste them as they are. In double quotes you have to write `\\` instead of `\`.
:::

### `integration`

Blocks and the input box, in PowerShell, Bash and Zsh. With `false` you get a regular terminal, with your shell's prompt.

| Default | Values | In the settings |
| --- | --- | --- |
| `true` | `true` or `false` | Command blocks and input box |

```toml title="config.toml"
[shell]
integration = false
```

## `[renderer]`

### `backend`

What draws the window. `"cpu"`, the processor, takes about 10 MB of memory and is the recommended one. `"gpu"`, the graphics card, takes between 60 and 90 MB and does better on 4K or 144 Hz screens. Applies when you open Lytra Term again.

| Default | Values | In the settings |
| --- | --- | --- |
| `"cpu"` | `"cpu"` or `"gpu"` | Drawn by |

```toml title="config.toml"
[renderer]
backend = "gpu"
```
