---
title: Shells
description: Qué shell se abre, cómo cambiarlo y qué funciona en cada uno.
---

## Cuál se abre

- **Windows:** PowerShell 7 si está instalado; si no, Windows PowerShell.
- **macOS y Linux:** el tuyo, el que diga `$SHELL`.

Para usar otro, elígelo en los ajustes, en **Shell**: salen los que tienes instalados. Vale para las pestañas y los paneles nuevos; los abiertos siguen con el suyo.

Si el tuyo no está en la lista, ponlo en [`program`](/es/configuration/#program):

```toml title="config.toml"
[shell]
program = "nu.exe"
```

## Qué funciona en cada uno

| Shell | Bloques y caja de entrada | Historial que lee |
| --- | --- | --- |
| PowerShell 7 y Windows PowerShell | Sí | El de PSReadLine |
| Bash y Git Bash | Sí | `~/.bash_history` |
| Zsh | Sí | `~/.zsh_history` |
| cmd, Fish, WSL, Nushell y otros | No | — |

Los que no tienen bloques funcionan como en cualquier terminal: escribes en el propio shell, con su prompt.

En los tres primeros, tu configuración se carga como siempre (perfil de PowerShell, `.bashrc`, `.zshrc`), con tus alias y funciones. Lo único que cambia es el prompt, que pasa a ser la cabecera de cada bloque.

:::note
Si abres Bash o Zsh con [`args`](/es/configuration/#args) distintos de `-i`, `-l` o `--login`, no hay bloques.
:::

## Usar tu propio prompt

Si prefieres el de Starship, Oh My Posh o el tuyo, desactiva los bloques en los ajustes (**Command blocks and input box**) o en el archivo:

```toml title="config.toml"
[shell]
integration = false
```

## Problemas conocidos

- **Zsh en Windows (MSYS2):** al cambiar el ancho de un panel puede borrarse la salida del comando anterior. En macOS y Linux no pasa.
