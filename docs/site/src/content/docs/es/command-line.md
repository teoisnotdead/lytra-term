---
title: Línea de comandos
description: Abrir Lytra Term en una carpeta desde otro programa o desde el Explorador.
---

```sh
lytra-term --new-window <carpeta>   # en una ventana nueva
lytra-term --new-tab <carpeta>      # en una pestaña de la última ventana usada
```

Sin argumentos abre una ventana en tu carpeta de usuario, o en [`working_directory`](/es/configuration/#working_directory). `--new-tab` abre una ventana si no hay ninguna; en macOS y Linux, de momento, la abre siempre.

## Desde el Explorador de Windows

Con el instalador, `Shift` + clic derecho en una carpeta, o en el espacio vacío dentro de ella, ofrece abrirla en Lytra Term, en una pestaña o en una ventana. En Windows 11 también está en **Mostrar más opciones**.

## Si algo no va bien

Lytra Term escribe avisos en la salida de errores, y la variable `RUST_LOG` da más detalle. En Windows hay que mandarlos a un archivo, porque el programa no tiene consola:

```powershell title="Windows"
$env:RUST_LOG = "lytra_term=debug"
Start-Process "$env:LOCALAPPDATA\Lytra Term\lytra-term.exe" -RedirectStandardError avisos.txt
```

```sh title="macOS y Linux"
RUST_LOG=lytra_term=debug lytra-term
```
