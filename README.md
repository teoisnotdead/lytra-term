# Lytra Term

Terminal rápida y muy ligera (~10 MB de memoria) con ideas de Warp. Escrita 100 % en Rust, sin Electron ni
webview.

## Estado: F1 en curso

- [x] Shell real vía ConPTY (Windows) / PTY (Linux, macOS): PowerShell 7 por defecto si existe
- [x] Emulación VT completa (colores 16/256/truecolor, negrita, subrayado, pantalla alternativa)
- [x] Dibujo por CPU (~10 MB de memoria) o, opcional, por GPU (wgpu: DirectX 12 / Vulkan / Metal / OpenGL)
- [x] Diseño oscuro estilo Warp: barra de título propia con pestañas, iconos y botones; cursor de barra
- [x] Pantalla "Starting PowerShell…" mientras arranca el shell (abajo, en la caja de entrada)
- [x] Fuentes del sistema con respaldo para símbolos (✓, box drawing, CJK)
- [x] Emojis a color, como los del panel de Windows (en macOS y en casi todo Linux, de momento, de un solo color)
- [x] Fuente Hack incluida (la de Warp) a 13 px; cursor de la caja de entrada que parpadea como en Warp
- [x] Pestañas (barra clicable, `+`), historial con rueda del ratón, selección y copiar/pegar
- [x] Configuración TOML que se aplica al guardar, sin reiniciar; los errores se muestran en la ventana
- [x] Ajustes en una pestaña (engranaje o `Ctrl+,`): tema, fuente, terminal (las que haya instaladas), carpeta inicial, historial, tamaño de la ventana… Cada cambio se aplica al momento y se escribe en `config.toml` sin tocar el resto del archivo, que se puede seguir editando a mano. Una flecha ↺ marca lo que no está en su valor por defecto y lo devuelve a él (`Supr` con el teclado); "Reset all" lo hace con todo
- [x] Temas como archivos en `%APPDATA%\lytra-term\themes\` (`dark`, `lytra`, `light` y `ember` incluidos). "New theme", en los ajustes, hace una copia del que usas y la abre junto a la terminal: al guardar se ven los colores nuevos. El lápiz de su tarjeta la vuelve a abrir
- [x] Fondo transparente: "Background opacity", en los ajustes, deja ver lo que hay detrás de la ventana; el texto sigue nítido. Con el dibujo por CPU (el normal). Probado en Windows; en macOS y Linux (en X11, con un compositor) compila, pero falta verlo en una pantalla
- [x] Paneles divididos: cada uno con su shell y su caja de entrada; clic o `Alt+flechas` para cambiar, arrastrar la línea para redimensionar. Los que no usas se ven algo más apagados; cuánto, en los ajustes ("Darken inactive panes")
- [x] Clics, arrastre y rueda del ratón para los programas que los piden (Claude Code, lazygit, vim); con `Shift` se selecciona texto como siempre
- [x] Avisos: cuando Claude Code termina o pide algo (o un programa hace sonar la campana) y no lo estás mirando, su pestaña muestra un punto y el icono de la barra de tareas parpadea
- [x] Buscar en la terminal con `Ctrl+F`: en pantalla y en todo el historial, sin distinguir mayúsculas, con los resultados resaltados
- [x] Métodos de entrada (IME): chino, japonés, coreano, y el panel de emojis de Windows (`Win+.`). Lo que compones se ve subrayado en el cursor, en la terminal, la caja de entrada, las búsquedas y el editor
- [x] Bash (también Git Bash en Windows) con lo mismo que PowerShell: bloques, caja de entrada, historial de `~/.bash_history`, autocompletado y coloreado. Se elige en los ajustes y vale para las pestañas y paneles nuevos
- [x] Zsh, el shell de macOS, con lo mismo; el historial, de `~/.zsh_history`. Tu `.zshrc` se carga igual que siempre (alias, plugins), pero el prompt es el de Lytra Term
- [x] Explorador de archivos: los archivos y carpetas que ignora `.gitignore` se ven más apagados, como en VS Code
- [x] La terminal se abre en tu carpeta de usuario (`~`), o en la de `[shell] working_directory`
- [x] Una pestaña o un panel nuevo se abre en la carpeta de la terminal en la que estás (p. ej. desde `lytra-web` se abre en `lytra-web`)
- [x] Menú del Explorador de Windows (con el instalador): `Shift` + clic derecho en una carpeta, o en el espacio vacío dentro de ella, abre Lytra Term ahí en una pestaña nueva (de la última ventana usada) o en una ventana nueva
- [x] Barra lateral: se arrastra su línea para agrandarla o achicarla (hasta la mitad de la ventana)
- [x] Explorador de archivos en la barra lateral (botón arriba a la izquierda o `Ctrl+Shift+B`): sigue la carpeta del shell; doble clic en una carpeta hace `cd`, en un archivo escribe su ruta
- [x] Editor de archivos: clic en un archivo del explorador y se abre a la derecha, una pestaña por archivo. Se edita como en cualquier editor (selección con Shift o arrastrando, `Ctrl+Z` / `Ctrl+Y`, `Ctrl+C` / `X` / `V`, `Ctrl+A`) y `Ctrl+S` guarda; un punto ● marca los cambios sin guardar. `Esc` o un clic en la terminal le devuelven el teclado
- [x] Confirmación al cerrar: si un archivo tiene cambios sin guardar, se pregunta si guardarlos (Guardar / No guardar / Cancelar); si una pestaña, panel o la ventana tiene un comando en marcha, se pregunta antes de cerrarlo (solo con la integración del shell)
- [x] Markdown formateado en un panel aparte: los `.md` se abren a la derecha con títulos, listas y tareas, citas, código, tablas y enlaces (los web abren el navegador, los relativos se abren aquí, los `#` saltan al título). El selector **Rendered / Raw** muestra el texto para editarlo y guardarlo
- [x] Enlaces en la salida de la terminal: con `Ctrl` se subrayan y `Ctrl` + clic los abre en el navegador, aunque ocupen varias líneas
- [x] Programas a pantalla completa (Claude Code, vim, less): se ven completos, con la caja de entrada reducida a una franja, y reciben la rueda del ratón
- [x] Al dejar el ratón sobre un botón o una pestaña, un mensaje dice qué hace y su atajo
- [x] Búsqueda global en la barra lateral (icono de la lupa o `Ctrl+Shift+F`): busca en los archivos de la carpeta mientras escribes, sin los que ignora `.gitignore`; un clic en un resultado abre el archivo en esa línea. `Aa` distingue mayúsculas y `.*` busca con expresiones regulares
- [x] Bloques estilo Warp en PowerShell: cabecera con carpeta, rama git y duración; fondo rojo si falla
- [x] La pestaña muestra la carpeta actual
- [x] Caja de entrada abajo estilo Warp: chips de carpeta y rama git, Ctrl+C limpia. La rama se mantiene al día aunque la cambie un programa abierto (Claude Code)
- [x] Coloreado de la línea: programa en verde, subcomando en azul
- [x] Panel de historial (↑) estilo Warp: título, hace cuánto se ejecutó cada comando y guía de teclas; compartido entre pestañas e incluye el historial de PowerShell (PSReadLine). Las horas se guardan en `%APPDATA%\lytra-term\history.tsv`
- [x] Autocompletado con Tab (programas, archivos y carpetas) y sugerencia en gris del historial (Tab o → la acepta)
- [ ] Caja de entrada: que un emoji compuesto (👨‍👩‍👧, 👍🏽, 🇨🇱) sea un solo carácter al moverse y borrar, como ya lo es en el editor de archivos
- [ ] Emojis compuestos: que se dibujen como uno solo, y no como varias caras

### Después (cuando no quede nada pendiente arriba)

- [x] Configuración: se queda en TOML, que admite comentarios que explican cada opción; para no tener que tocarlo están los ajustes, y lo explicará la documentación
- [x] Documentación, como la de cualquier programa: en [`docs/site`](docs/site), hecha con Astro Starlight, en inglés y español. Va dentro del programa: "Documentation", en los ajustes, la abre en el navegador sin internet (falta publicarla en la web)
- [ ] Instalación explicada para cada sistema (Windows, macOS, Linux), con un comando: `curl`, `brew`, `winget`… Antes hay que publicar versiones descargables, también para macOS y Linux

## Uso

```sh
cargo r              # optimizado, recompila en ~2 s tras un cambio (perfil `fast`)
cargo run --release  # el ejecutable final, con LTO: ~1 min tras cada cambio
```

### Instalador (Windows)

```sh
cargo install cargo-packager --locked  # solo la primera vez
cargo installer                        # compila (también la documentación) y crea target/release/lytra-term_<versión>_x64-setup.exe
```

Instala en `%LOCALAPPDATA%\Lytra Term` sin pedir administrador, con acceso en el menú Inicio, y se quita desde
"Aplicaciones instaladas". La configuración y el historial (`%APPDATA%\lytra-term`) no se tocan. Para actualizar,
cierra Lytra Term y abre el instalador nuevo: si está abierta, el instalador avisa y, al aceptar, la
cierra con todo lo que tenga en marcha.

También añade al menú del Explorador "Abrir Lytra Term en una pestaña nueva" y "… en una ventana nueva"
(`Shift` + clic derecho, o "Mostrar más opciones"); al desinstalar se quitan. Lo mismo desde una terminal:
`lytra-term --new-tab <carpeta>` y `lytra-term --new-window <carpeta>`.

| Atajo | Acción |
|---|---|
| `Ctrl+Shift+T` | Nueva pestaña |
| `Ctrl+Shift+D` / `Ctrl+Shift+E` | Dividir el panel: nuevo a la derecha / abajo |
| `Alt+flechas` (o `Ctrl+Alt+flechas`) | Ir al panel de ese lado |
| `Ctrl+Shift+W` | Cerrar el panel (con el último, la pestaña) |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Pestaña siguiente / anterior |
| `Alt+1..9` | Ir a la pestaña N |
| `Ctrl+C` | Copiar si hay selección; si no, interrumpir (^C) |
| `Ctrl+Shift+C` / `Ctrl+Shift+V` (`Ctrl+V` en Windows) | Copiar / pegar |
| `Shift+Enter` o `Ctrl+Enter` en Claude Code | Salto de línea sin enviar |
| `Ctrl+V` con una imagen copiada, en Claude Code | Adjuntar la imagen (un archivo copiado pega su ruta) |
| `Shift` + arrastrar | Seleccionar texto en un programa que usa el ratón |
| `Ctrl` + clic en un enlace | Abrirlo en el navegador |
| Clic derecho | Copiar selección, o pegar |
| `Shift+RePág` / `Shift+AvPág` | Desplazar historial |
| `Ctrl+=` / `Ctrl+-` / `Ctrl+0`, o `Ctrl` + rueda | Agrandar / achicar / restablecer fuente. El tamaño se recuerda: las ventanas que abras después lo usan |
| `Ctrl+F` | Buscar en la salida del panel. `Enter` / `↑` va al resultado anterior (hacia arriba), `Shift+Enter` / `↓` al siguiente, `Esc` cierra. En programas a pantalla completa (vim, less) la tecla es del programa |
| `Ctrl+Shift+F` | Buscar en los archivos de la carpeta. `↑` / `↓` eligen un resultado, `Enter` lo abre, `Esc` vuelve a la terminal |
| `Ctrl+Shift+B` o el botón de arriba a la izquierda | Mostrar u ocultar el explorador de archivos |
| `Ctrl+,` o el engranaje de la barra | Abrir los ajustes. Con el teclado: `↑` / `↓` eligen una opción, `←` / `→` la cambian, `Enter` abre su lista, `Supr` la devuelve a su valor por defecto |
| `↑` / `↓` (caja de entrada) | Abrir el historial (filtrado por lo escrito) y moverse; `Enter` lo pone en la línea |
| `Tab` / `Shift+Tab` | Aceptar la sugerencia en gris; si no hay, completar la palabra. Con la lista abierta, siguiente / anterior |
| `→` o `Fin` al final de la línea | Aceptar la sugerencia en gris (igual que `Tab`) |
| `Esc` | Cerrar la lista; si no hay, borrar la línea |

Configuración: el engranaje de la barra de título (o `Ctrl+,`) abre los ajustes, y su botón "Open config.toml", el archivo, donde están también las opciones avanzadas (argumentos del shell, colores sueltos); ver [`docs/config.example.toml`](docs/config.example.toml).
Modo de dibujo: `[renderer] backend = "cpu" | "gpu"` (ver `docs/ARCHITECTURE.md` para las mediciones). Logs: `RUST_LOG=lytra=debug`.

## Desarrollo

```sh
cargo test --workspace                                  # tests
cargo clippy --workspace --all-targets -- -D warnings   # lint (sin warnings)
cargo fmt --all                                         # formato
```

La documentación para quien usa la terminal está en [`docs/site`](docs/site) y necesita Node 22.23 o posterior y pnpm:

```sh
cd docs/site
pnpm install
pnpm dev      # http://localhost:4321, se actualiza al guardar
pnpm build    # el sitio, en docs/site/dist
```

El programa lleva dentro lo que haya en `docs/site/dist` al compilarlo, y lo sirve en `http://127.0.0.1:47750` al
pulsar "Documentation" en los ajustes. Sin compilar la documentación también funciona, pero sin ese botón; el
instalador la compila siempre, así que necesita pnpm.

Cada página es un archivo de `src/content/docs` (inglés) y otro con el mismo nombre en `src/content/docs/es`
(español). Un test avisa si a la de configuración le falta una opción o tiene mal su valor por defecto, en
cualquiera de los dos idiomas; las muestras de los temas salen de los colores del código.

La arquitectura y las decisiones de diseño están en [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md).
Convenciones: código y comentarios en inglés; `unsafe` prohibido a nivel de workspace; errores con
`thiserror` en librerías y `anyhow` en la app; la lógica pura lleva tests unitarios.

Requisitos: Rust estable (≥ 1.88). Nada más para la terminal: sin variables de entorno ni claves.
