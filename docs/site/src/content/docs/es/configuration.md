---
title: Configuración
description: Todas las opciones de Lytra Term, con sus valores y un ejemplo de cada una.
---

Casi todo se cambia en la pestaña de ajustes: pulsa el engranaje o `Ctrl+,`.

![La pestaña de ajustes. Una flecha marca las opciones que no están en su valor por defecto.](../../../assets/settings.png)

Cada cambio se aplica al momento. Una flecha ↺ marca lo que has cambiado y lo devuelve a su valor por defecto; **Reset all** lo hace con todo, después de preguntar.

## El archivo

Los ajustes se guardan en `config.toml`. El botón **Open config.toml** lo abre, y si no existe crea uno con todas las opciones explicadas.

| Sistema | Dónde está |
| --- | --- |
| Windows | `%APPDATA%\lytra-term\config.toml` |
| macOS | `~/Library/Application Support/lytra-term/config.toml` |
| Linux | `~/.config/lytra-term/config.toml` |

El archivo se divide en secciones, con su nombre entre corchetes, y cada opción va en una línea de su sección. Escribe solo las que quieras cambiar:

```toml title="config.toml"
[font]
family = "Cascadia Mono"
size = 12

[window]
opacity = 90
```

Guarda y se aplica. Dos excepciones: las opciones de `[shell]` y `lines` valen para las pestañas que abras después, y `backend`, al volver a abrir Lytra Term.

:::tip[Si algo está mal escrito]
La ventana dice en qué línea está el error y sigue con los ajustes que tenía. Si ya estaba mal al abrir Lytra Term, arranca con los valores por defecto. Tu archivo no se toca.
:::

## `[theme]`

### `preset`

El tema, por su nombre: uno de los incluidos (`dark`, `lytra`, `light`, `ember`) o uno tuyo.

| Por defecto | Valores | En los ajustes |
| --- | --- | --- |
| `"dark"` | El nombre de un tema | Theme |

```toml title="config.toml"
[theme]
preset = "lytra"
```

En esta sección también puedes cambiar colores sueltos del tema: están en [Temas](/es/themes/#los-colores).

## `[font]`

### `family`

La fuente del texto. Hack viene con Lytra Term; cualquier otra tiene que estar instalada y ser de ancho fijo.

| Por defecto | Valores | En los ajustes |
| --- | --- | --- |
| `"Hack"` | El nombre de una fuente | Font |

```toml title="config.toml"
[font]
family = "Consolas"
```

### `size`

El tamaño del texto, en puntos. Los ajustes lo muestran en píxeles: 9.75 puntos son 13 píxeles.

| Por defecto | Valores | En los ajustes |
| --- | --- | --- |
| `9.75` | De 6 a 48 | Font size |

```toml title="config.toml"
[font]
size = 12
```

`Ctrl` y la rueda del ratón también lo cambian. Ese tamaño se recuerda para las ventanas siguientes hasta que lo restablezcas con `Ctrl+0` o cambies esta opción.

## `[window]`

### `padding`

El espacio alrededor del texto de la terminal, en píxeles.

| Por defecto | Valores | En los ajustes |
| --- | --- | --- |
| `16.0` | 0 o más | Margin |

```toml title="config.toml"
[window]
padding = 8
```

### `width`

El ancho de la ventana al abrirse, en píxeles. No cambia las que ya están abiertas.

| Por defecto | Valores | En los ajustes |
| --- | --- | --- |
| `1000` | Un número entero | Size |

```toml title="config.toml"
[window]
width = 1200
height = 800
```

### `height`

El alto de la ventana al abrirse, en píxeles.

| Por defecto | Valores | En los ajustes |
| --- | --- | --- |
| `640` | Un número entero | Size |

### `opacity`

Lo sólido que es el fondo, en porcentaje. Con menos de 100 se ve lo que hay detrás de la ventana; el texto sigue nítido.

| Por defecto | Valores | En los ajustes |
| --- | --- | --- |
| `100` | De 0 a 100 | Background opacity |

```toml title="config.toml"
[window]
opacity = 85
```

Solo funciona con `backend = "cpu"`, que es lo normal.

### `inactive_dim`

Cuánto se apagan los paneles que no estás usando cuando divides una pestaña, en porcentaje. Con 0 se ven todos igual.

| Por defecto | Valores | En los ajustes |
| --- | --- | --- |
| `20` | De 0 a 100 | Darken inactive panes |

```toml title="config.toml"
[window]
inactive_dim = 10
```

## `[scrollback]`

### `lines`

Cuántas líneas se guardan por encima de la pantalla, en cada terminal. Vale para las pestañas nuevas.

| Por defecto | Valores | En los ajustes |
| --- | --- | --- |
| `10000` | Un número entero | History |

```toml title="config.toml"
[scrollback]
lines = 50000
```

### `wheel_lines`

Cuántas líneas avanza cada paso de la rueda del ratón.

| Por defecto | Valores | En los ajustes |
| --- | --- | --- |
| `3` | Un número entero | Mouse wheel |

```toml title="config.toml"
[scrollback]
wheel_lines = 5
```

## `[shell]`

Las cuatro valen para las pestañas y los paneles nuevos. Más en [Shells](/es/shells/).

### `program`

El shell que se abre: su nombre, o su ruta si no está en el `PATH`.

| Por defecto | Valores | En los ajustes |
| --- | --- | --- |
| [El de tu sistema](/es/shells/#cuál-se-abre) | Un programa | Shell |

```toml title="config.toml"
[shell]
program = "C:/Program Files/Git/bin/bash.exe"
```

### `args`

Los argumentos con los que se abre `program`. Sin `program` no hacen nada.

| Por defecto | Valores | En los ajustes |
| --- | --- | --- |
| `[]` | Una lista de textos | Solo en el archivo |

```toml title="config.toml"
[shell]
program = "pwsh.exe"
args = ["-NoLogo"]
```

### `working_directory`

La carpeta de la primera pestaña. Las demás se abren en la de la terminal en la que estés.

| Por defecto | Valores | En los ajustes |
| --- | --- | --- |
| Tu carpeta de usuario | Una carpeta | Starting folder |

```toml title="config.toml"
[shell]
working_directory = 'C:\Users\yo\proyectos'
```

:::tip
Pon las rutas de Windows entre comillas simples, como aquí, y podrás pegarlas tal cual. Entre comillas dobles hay que escribir `\\` en lugar de `\`.
:::

### `integration`

Los bloques y la caja de entrada, en PowerShell, Bash y Zsh. Con `false`, la terminal es una normal, con el prompt de tu shell.

| Por defecto | Valores | En los ajustes |
| --- | --- | --- |
| `true` | `true` o `false` | Command blocks and input box |

```toml title="config.toml"
[shell]
integration = false
```

## `[renderer]`

### `backend`

Quién dibuja la ventana. `"cpu"`, el procesador, usa unos 10 MB de memoria y es lo recomendado. `"gpu"`, la tarjeta gráfica, usa entre 60 y 90 MB y va mejor en pantallas 4K o de 144 Hz. Vale al volver a abrir Lytra Term.

| Por defecto | Valores | En los ajustes |
| --- | --- | --- |
| `"cpu"` | `"cpu"` o `"gpu"` | Drawn by |

```toml title="config.toml"
[renderer]
backend = "gpu"
```
