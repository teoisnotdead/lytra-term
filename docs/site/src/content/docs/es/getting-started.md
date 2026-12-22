---
title: Primeros pasos
description: La ventana de Lytra Term, qué probar primero y cómo instalarla.
---

## La ventana

![Ventana dividida: el explorador de archivos a la izquierda y dos paneles, el de la derecha activo.](../../../assets/panes.png)

- **Arriba**, las pestañas. `+` abre otra en la misma carpeta y el engranaje abre los [ajustes](/es/configuration/).
- **Abajo**, la caja de entrada: ahí escribes los comandos. Encima muestra la carpeta y la rama de git.
- **A la izquierda**, el explorador de archivos, que se abre y se cierra con `Ctrl+Shift+B`.

Deja el ratón sobre cualquier botón para ver qué hace y su atajo.

## Lo primero que conviene probar

1. Escribe un comando y pulsa `Enter`. Su salida queda en un bloque, con la carpeta y lo que tardó.
2. Pulsa `↑` para ver el historial, y sigue escribiendo para filtrarlo.
3. Pulsa `Ctrl+Shift+D` para dividir la pestaña en dos.
4. Pulsa `Ctrl+,` y elige un [tema](/es/themes/).

## Esta documentación

Viene dentro de Lytra Term: se abre con el botón **Documentation** de los ajustes, funciona sin internet y es siempre la de la versión que tienes. Deja de responder cuando cierras la ventana desde la que la abriste; para volver a verla, pulsa el botón otra vez.

## Instalarla en otro equipo

Todavía no hay versiones publicadas para descargar. En Windows basta con copiar y abrir el instalador, `lytra-term_*-setup.exe`: no pide permisos de administrador y añade Lytra Term al menú Inicio y al del Explorador.

:::caution
Si Lytra Term está abierta, el instalador lo avisa y, al aceptar, cierra todas sus ventanas con lo que tengan en marcha.
:::

En macOS y Linux, de momento, hay que compilarla.

### Compilar desde el código

Hace falta [Rust](https://rustup.rs) 1.88 o posterior:

```sh
cargo run --release
```

El instalador de Windows lleva dentro esta documentación, así que para crearlo también hacen falta Node 22.23 o posterior y [pnpm](https://pnpm.io):

```sh
cargo install cargo-packager --locked   # solo la primera vez
cargo installer                         # lo deja en target/release
```
