---
title: Using the terminal
description: Blocks, input box, panes, files, search and Claude Code.
---

## Blocks

A command and its output make a block. Its header tells which folder it ran in, the git branch and how long it took. If the command fails, the block has a red background.

![Two blocks; the second one, in red, is a command that failed.](../../assets/blocks.png)

Blocks and the input box work with PowerShell, Bash and Zsh; with other shells you get a regular terminal. More in [Shells](/shells/).

## The input box

- **Suggestions:** as you type, the rest of a command from your history shows in gray. `Tab` or `→` accept it.
- **Completion:** with no suggestion, `Tab` completes programs, files and folders.
- **History:** `↑` opens the list, filtered by what you have typed. All tabs share it, and it includes your shell's.

## Tabs and panes

A new tab or pane opens in the folder of the terminal you are in. `Ctrl+Shift+D` splits to the right and `Ctrl+Shift+E` splits down. To move to another pane, click it or press `Alt` and an arrow; to resize them, drag the line between them.

The panes you are not using look a little darker. How much is up to [`inactive_dim`](/configuration/#inactive_dim).

If you close a tab, a pane or the window while a command is running, Lytra Term asks first.

## Files

The explorer (`Ctrl+Shift+B`) follows the terminal's folder. Files that `.gitignore` ignores look dimmed.

- **Click a file:** opens it on the right, to read or edit. `Ctrl+S` saves, and a dot ● marks unsaved changes.
- **Double-click a folder:** goes there with `cd`.
- **Double-click a file:** types its path in the input box.

`.md` files open formatted. The **Rendered / Raw** switch shows the text, to edit it.

## Search

- **In the terminal** (`Ctrl+F`): searches the screen and everything above it.
- **In the files** (`Ctrl+Shift+F`): searches the folder as you type, except what `.gitignore` ignores. `Aa` matches case and `.*` uses regular expressions.

## Links

Hold `Ctrl` to underline the links in the output, and click one to open it in the browser.

## Claude Code

Lytra Term is made to work with it:

- `Shift+Enter` or `Ctrl+Enter` write a new line without sending.
- `Ctrl+V` with a copied image attaches it.
- When it finishes or needs something and you are not looking, its tab shows a dot and the taskbar icon flashes.
- It gets the clicks and the mouse wheel. To select text, drag with `Shift`.
