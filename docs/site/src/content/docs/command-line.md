---
title: Command line
description: Opening Lytra Term in a folder from another program or from Explorer.
---

```sh
lytra-term --new-window <folder>   # in a new window
lytra-term --new-tab <folder>      # in a tab of the last window used
```

Without arguments it opens a window in your home folder, or in [`working_directory`](/configuration/#working_directory). `--new-tab` opens a window if there is none; on macOS and Linux, for now, it always does.

## From Windows Explorer

With the installer, `Shift` + right click on a folder, or on the empty space inside one, offers to open it in Lytra Term, in a tab or in a window. On Windows 11 it is also under **Show more options**.

## If something goes wrong

Lytra Term writes warnings to standard error, and the `RUST_LOG` variable gives more detail. On Windows they have to go to a file, because the program has no console:

```powershell title="Windows"
$env:RUST_LOG = "lytra_term=debug"
Start-Process "$env:LOCALAPPDATA\Lytra Term\lytra-term.exe" -RedirectStandardError warnings.txt
```

```sh title="macOS and Linux"
RUST_LOG=lytra_term=debug lytra-term
```
