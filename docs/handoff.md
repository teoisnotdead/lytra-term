# Handoff: Lytra Notes

Estado del trabajo para crear Lytra Notes, una app de notas local en Markdown, a partir de piezas de Lytra Term.
Este repo es público: aquí no van rutas personales, correos ni contenido de notas reales.

## Estado

| Fase | Qué incluye | Estado |
|---|---|---|
| 0. Base | Rama, este archivo, generador de notas, punto de comparación | **Terminada** |
| 1. Separar crates | Los `lytra-ui-*`, un commit por crate, Term igual | **Terminada**, falta que el usuario pruebe Term |
| 2. Ventana y lectura | Repo `lytra-notes`, abrir y recordar carpeta, explorador, pestañas, Rendered, ícono provisional | Pendiente |
| 3a. Editar | Ajuste de línea, edición con fuente proporcional, elegir la fuente de lectura, negrita y cursiva a la vez | Pendiente |
| 3b. Guardado seguro | Autoguardado, guardado atómico, aviso de cambio externo | Pendiente |
| 4. Explorador completo | Crear, renombrar, mover, papelera | Pendiente |
| 5. Índice y búsqueda | Caché, cambios externos, título y contenido | Pendiente |
| 6. Enlaces | `[[nota]]`, autocompletado, backlinks, actualizar al renombrar | Pendiente |
| 7. Nota diaria y captura | Carpeta, formato de fecha, atajo global, bandeja, ajustes | Pendiente |
| 8. Preguntar a mis notas | Opción nueva en Term y el botón | Pendiente |
| 9. Cierre | Mediciones finales en release e instalador | Pendiente |

Al final de cada fase se para, para que el usuario la pruebe. Sin push ni publicación hasta que lo pida.

**Hasta cerrar la 3b, usar Notes solo con una copia de las notas.** Hay que recordárselo al usuario al entregar las
fases 2, 3a y 3b.

## Decisiones

- **Dos repos.** Los crates compartidos viven en `lytra-term` con el nombre `lytra-ui-*`; `lytra-notes` los usará
  fijados a un commit. `lytra-notes` se crea al comenzar la fase 2, local, en una carpeta hermana de `lytra-term`. No
  se sube hasta que el usuario lo pida, y entonces será privado.
- **No se extraen** `app.rs`, `files.rs` ni `sidebar.rs`: mezclan demasiado de la terminal. Notes escribe los suyos.
- **OpenCode** queda deshabilitado hasta probar un modo de solo lectura real. Claude Code va con
  `--tools "Read,Glob,Grep" --disallowedTools "mcp__*"`; Codex, con `--sandbox read-only --ask-for-approval never`. Las
  opciones salen de su documentación (2026-12-22); falta probarlas.
- **Bandeja del sistema** activable, para que el atajo de captura funcione con la ventana cerrada. Notes no se inicia
  con Windows por defecto.
- **El caché** va fuera de la carpeta de notas. Al borrar una nota o excluir una carpeta, su texto también sale de él.
- **Fuera de la V1:** *kerning* y emojis compuestos dibujados como uno solo.
- **Al crear `lytra-notes`** se mueven allá este archivo, las decisiones de Notes y `tools/sample-notes`. En `lytra-term`
  queda solo lo de los crates compartidos.
- **La búsqueda** ignora mayúsculas y tildes.
- **Un solo archivo de ícono**, `assets/icon/lytra-notes.ico`. Notes no dibuja su logo por código, como hace Term.

## Pendiente en Term

Se arreglan después de que el usuario apruebe la fase 1, en commits aparte:

- [ ] El explorador (`sidebar.rs`, `list_dir`) corta en 2.000 entradas por carpeta **antes** de ordenar: en una con más,
  faltan archivos sin aviso.
- [ ] El test `a_header_that_wraps_after_a_resize_is_one_block` cuenta las filas de una cabecera que incluye el nombre de
  la rama: falla en una rama de nombre largo.

## Pruebas pedidas por fase

- **3a:** tildes, ñ, teclas muertas, emojis, selección y cursor en líneas ajustadas, y una nota de 10.000 líneas. Un emoji compuesto (familia, tono de piel, bandera) no rompe el
  cursor ni daña el texto al borrar.
- **5:** al borrar una nota o excluir una carpeta, su texto no queda en el archivo del caché.
- **8:** cada CLI, al pedirle que cree y edite un archivo, deja la carpeta idéntica, y no lee fuera de ella sin pedir
  permiso.

## Punto de comparación de Term (commit b00482c, Windows)

- `cargo test --workspace`: 249 tests, todos bien. Clippy con `-D warnings` y `cargo fmt --check`: limpios.
- Con shells reales (`-- --ignored`): 3 de Bash y 5 de PowerShell, todos bien. No se corrió el de Zsh.
- 13 capturas de una copia aislada (Markdown, editor, diálogo, búsqueda, IME, ajustes, tema claro, paneles), repetibles
  píxel a píxel salvo por el puntero del ratón.
- Memoria en reposo de esa copia, perfil `fast`: 18,4 MB privados (mediana de 9 arranques).

## Resultado de la fase 1

| | Fase 0 | Fase 1 |
|---|---|---|
| `cargo test --workspace` | 249 bien | 250 bien (uno nuevo, de `lytra-ui-theme`) |
| Bash y PowerShell reales | 3 y 5 bien | 3 y 5 bien |
| Capturas | 13 | 13 idénticas píxel a píxel |
| Memoria en reposo (mediana de 9) | 18,41 MB | 18,34 MB |

- Los seis crates están descritos en `docs/ARCHITECTURE.md`. Ninguno depende de `lytra-term*`.
- Las capturas son con el dibujo por CPU: el de GPU (`backend = "gpu"`) hay que mirarlo a mano.
- `Dialog` es genérico: cada app define sus respuestas, y Escape pulsa el último botón.
- Los comentarios de los archivos de tema nombran a la app que los escribe (`Owner`).
- El filtro de log pasó de `lytra_term` a `lytra`, para incluir los crates compartidos: `RUST_LOG=lytra=debug`. El de antes
  sigue sirviendo para lo que es solo de Term.

## Fuentes para leer notas

El dibujo ya admite fuentes proporcionales: la vista Rendered usa Segoe UI en Windows. Lo que falta:

- **Elegir la familia.** Hoy la de interfaz sale de una lista fija (`UI_FAMILIES` en `font.rs`); solo la monoespaciada
  se configura.
- **Editar con ella.** El editor coloca cada carácter en una columna de ancho fijo. En la 3a el ajuste de línea hay que
  hacerlo de nuevo, así que conviene que mida cada carácter desde el principio y sirva para ambas.
- **Negrita y cursiva a la vez** se ve solo en negrita.
- No hay *kerning* ni ligaduras, y los emojis compuestos (familias, tonos de piel) se ven separados.

## Notas de prueba

```sh
cd tools/sample-notes
cargo run --release -- <carpeta nueva> [--notes 5000] [--words 300] [--seed 1]
```

Siempre da las mismas notas con las mismas opciones, y se niega a escribir en una carpeta que ya tenga algo. Incluye
los casos difíciles: 10.000 líneas, 500 enlaces a una misma nota, nombres repetidos, enlaces dentro de código, CRLF,
nota vacía y una carpeta con más de 2.000 notas. Es un proyecto aparte, que no entra en el build ni en el CI de Term, y
se mueve a `lytra-notes` en la fase 2.

## Cosas a saber

- El nombre de esta rama es corto por el test de la cabecera (ver "Pendiente en Term").
- En Notes, el explorador no puede heredar el corte de 2.000 entradas de `sidebar.rs`.
- La primera lectura de 5.000 notas recién escritas tardó 5,9 s con 8 hilos (27 s con uno) y las siguientes, unos
  70 ms; probablemente sea el antivirus. El índice no puede bloquear la ventana.
