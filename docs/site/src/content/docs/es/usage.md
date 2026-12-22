---
title: Usar la terminal
description: Bloques, caja de entrada, paneles, archivos, búsqueda y Claude Code.
---

## Bloques

Cada comando y su salida forman un bloque. La cabecera dice en qué carpeta se ejecutó, la rama de git y cuánto tardó. Si el comando falla, el bloque se ve con el fondo rojo.

![Dos bloques; el segundo, en rojo, es de un comando que falló.](../../../assets/blocks.png)

Los bloques y la caja de entrada funcionan con PowerShell, Bash y Zsh; con otros shells la terminal es la de siempre. Más en [Shells](/es/shells/).

## La caja de entrada

- **Sugerencias:** mientras escribes aparece en gris el final de un comando del historial. `Tab` o `→` lo aceptan.
- **Completar:** si no hay sugerencia, `Tab` completa programas, archivos y carpetas.
- **Historial:** `↑` abre la lista, filtrada por lo que llevas escrito. Es común a todas las pestañas e incluye el de tu shell.

## Pestañas y paneles

Una pestaña o un panel nuevo se abre en la carpeta de la terminal en la que estás. `Ctrl+Shift+D` divide hacia la derecha y `Ctrl+Shift+E`, hacia abajo. Para cambiar de panel haz clic en él o pulsa `Alt` y una flecha; para cambiar su tamaño, arrastra la línea que los separa.

Los paneles que no estás usando se ven algo más apagados. Cuánto, lo decide [`inactive_dim`](/es/configuration/#inactive_dim).

Si cierras una pestaña, un panel o la ventana con un comando en marcha, Lytra Term pregunta antes.

## Archivos

El explorador (`Ctrl+Shift+B`) sigue a la carpeta de la terminal. Los archivos que ignora `.gitignore` se ven apagados.

- **Clic en un archivo:** lo abre a la derecha, para leerlo o editarlo. `Ctrl+S` guarda, y un punto ● marca los cambios sin guardar.
- **Doble clic en una carpeta:** va a ella con `cd`.
- **Doble clic en un archivo:** escribe su ruta en la caja de entrada.

Los `.md` se abren con formato. El selector **Rendered / Raw** pasa al texto, para editarlo.

## Buscar

- **En la terminal** (`Ctrl+F`): busca en la pantalla y en todo lo que quedó arriba.
- **En los archivos** (`Ctrl+Shift+F`): busca en la carpeta mientras escribes, sin lo que ignora `.gitignore`. `Aa` distingue mayúsculas y `.*` usa expresiones regulares.

## Enlaces

Mantén `Ctrl` para que los enlaces de la salida se subrayen, y haz clic para abrirlos en el navegador.

## Claude Code

Lytra Term está pensada para trabajar con él:

- `Shift+Enter` o `Ctrl+Enter` escriben un salto de línea sin enviar.
- `Ctrl+V` con una imagen copiada la adjunta.
- Cuando termina o te pide algo y no lo estás mirando, su pestaña muestra un punto y el icono de la barra de tareas parpadea.
- Los clics y la rueda del ratón le llegan a él. Para seleccionar texto, arrastra con `Shift`.
