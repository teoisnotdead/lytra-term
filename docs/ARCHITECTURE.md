# Arquitectura

Lytra Term es un workspace de Cargo con crates pequeños y con una sola responsabilidad cada uno.
Las dependencias van **siempre hacia abajo**: ningún crate conoce a los que están por encima.

```
                  lytra-term                    ventana (winit), teclado/ratón, pestañas, layout
        ┌─────────────┴──────────────┐
 lytra-term-terminal          lytra-term-config
 PTY + VT                     config.toml
        └─────────────┬──────────────┘
 ─────────────────────┼───────────────────────  de aquí abajo, compartido con otras apps Lytra
            lytra-ui-widgets                    iconos, diálogos, avisos, campos de texto, IME
            lytra-ui-markdown                   vista de Markdown
                      │
    ┌─────────────────┼─────────────────┐
 lytra-ui-render   lytra-ui-theme   lytra-ui-text
 CPU o GPU (wgpu)  colores, temas   documento, línea
    └────────┬────────┘
       lytra-ui-core                            tipos (Rgb, Rect, ScreenSnapshot, ...)
```


| Crate | Responsabilidad | No sabe nada de |
|---|---|---|
| `lytra-term-config` | Leer `config.toml`, cambiar un ajuste sin tocar el resto del archivo (`edit.rs`), valores por defecto, dónde está la carpeta `themes/`, avisar cuando algo cambia (un hilo que mira fecha y tamaño cada segundo). | Ventanas, GPU, shells. |
| `lytra-term-terminal` | Lanzar el shell (ConPTY / PTY Unix), emular VT, codificar teclas, selección. | Ventanas y GPU. |
| `lytra-term` | Orquestar: ventana, barra de título propia, eventos, atajos, pestañas, layout, portapapeles. | Detalles de VT o del dibujo. |
| `lytra-ui-core` | Tipos de dominio: colores, rectángulos, tamaños, `ScreenSnapshot` (la "foto" de una grilla). | Todo lo demás. |
| `lytra-ui-render` | Dibujar texto, iconos, rectángulos y grillas (CPU o GPU); fuentes y caché de glifos. | Qué es una terminal; winit. |
| `lytra-ui-theme` | Los colores: temas incluidos y los de una carpeta que elige la app; leer TOML y decir en qué línea está el error. | Dónde guarda cada app su configuración. |
| `lytra-ui-text` | Editar texto sin dibujarlo: documento con cursor, selección y deshacer (`buffer`), y campo de una línea (`editor`). | Ventanas, fuentes, archivos. |
| `lytra-ui-markdown` | Pasar Markdown a bloques, ajustarlo al ancho y dibujarlo; `paint_cached` salta lo que no se ve. | Archivos y paneles. |
| `lytra-ui-widgets` | Iconos, diálogos (cada app pone sus respuestas), avisos, ayudas, campo de texto, IME, parpadeo del cursor, bordes de la ventana. | Qué hace cada botón. |

Los `lytra-ui-*` no dependen de ningún `lytra-term*`, para que otras apps Lytra puedan usarlos.

## Decisiones clave

1. **El renderer consume `ScreenSnapshot`, no el estado del emulador.** La terminal "saca una foto" ya
   resuelta (colores finales, cursor, selección) y el renderer la dibuja. Así podemos cambiar el emulador
   o el renderer sin tocar el otro, y la UI (bloques, paleta, autocompletado) dibuja sus propias
   grillas con el mismo renderer.
2. **Puertos y adaptadores.** Las sesiones avisan a la UI mediante el trait `SessionObserver`; la app lo
   implementa con un `EventLoopProxy` de winit. La terminal no depende de winit.
3. **Emulación VT delegada a `alacritty_terminal`**, envuelta detrás de `Session`. Es un parser probado en
   producción; nadie fuera de `lytra-term-terminal` lo importa, así que se puede reemplazar.
4. **Una lista plana de primitivas por frame.** Todo (fondos, cursor, glifos, iconos) es un `DrawCmd`; en GPU
   eso es un solo draw call instanciado, en CPU un recorrido lineal.
5. **Cero CPU en reposo.** `ControlFlow::Wait`: solo se redibuja cuando llega salida del shell o hay
   input, y como máximo 60 veces por segundo. Sin cursor parpadeante (cada parpadeo es un frame).
6. **Multiplataforma desde el día 1.** winit, wgpu y `alacritty_terminal` funcionan en Windows, macOS y
   Linux. Lo específico de cada plataforma se aísla (búsqueda de fuentes, shell por defecto).
7. **Lógica pura separada y testeada.** Codificación de teclas, colores, pestañas, layout, barra de
   pestañas, empaquetado del atlas y configuración no dependen de E/S y tienen tests unitarios.
8. **Una ventana, un proceso.** Para abrir una pestaña desde fuera (`--new-tab`, el menú del Explorador), el
   proceso nuevo le pasa la carpeta a la última ventana usada por un *named pipe* con su id
   (`handoff.rs`) y termina; si ninguna responde, abre la suya. Solo en Windows.
9. **Un solo camino para el IME.** Todo lo que recibe texto devuelve al dibujarse su `Caret` (dónde está el
   cursor y con qué estilo escribe). La app se queda con el del campo que tiene el teclado, dibuja ahí lo que
   se está componiendo y le dice al sistema dónde abrir su ventana (`ime.rs`). Un campo nuevo solo tiene que
   devolver su `Caret` y aceptar el texto en `App::type_composed`. En la terminal se usa la posición del
   cursor aunque el programa lo tenga oculto.

## Flujo de un frame

```
shell ─▶ ConPTY ─▶ hilo lector (alacritty EventLoop) ─▶ Term (grilla)
                                     │ SessionEvent::Wakeup
                                     ▼
            winit EventLoop ─▶ about_to_wait (máx. 60 fps, agrupa ráfagas) ─▶ App::render()
                                ├─ Session::snapshot(theme) ─▶ ScreenSnapshot
                                └─ Renderer::render(|painter| …)
                                     ├─ Chrome::paint   (barra de título, pestañas, botones)
                                     ├─ Painter::grid   (la terminal)
                                     └─ lista de DrawCmd ─▶ backend CPU (por defecto) o GPU
```

## Renderer: CPU por defecto, GPU opcional

`lytra-ui-render` tiene dos backends detrás de la misma API (`Painter`): el `Painter` hace el layout de texto y
cachea los glifos una sola vez, y cada backend solo rasteriza una lista de `DrawCmd`.

Medido en esta PC (release, 1 pestaña, "Memoria" del Administrador de tareas):

| Configuración | Memoria en reposo | Con salida masiva | CPU con salida masiva |
|---|---|---|---|
| GPU DirectX 12 (antes de `MemoryHints::MemoryUsage`) | 123 MB | — | — |
| GPU DirectX 12 | 62 MB | 88 MB | 2,1 % |
| GPU Vulkan / OpenGL | 74 / 47 MB | — | — |
| CPU + fuentes con `fontdue` | 53 MB | — | — |
| **CPU + fuentes con `ab_glyph` (actual)** | **10 MB** | 37 MB* | 3,2 % |

\* El aumento con salida masiva es el historial (10 000 líneas), no el dibujo.

Conclusiones:

- Con GPU, la mayor parte de la memoria es el **driver gráfico** cargado dentro del proceso; no se puede bajar
  desde nuestro código. Dibujar por CPU evita cargar el driver: un frame completo de 1000×640 cuesta ~1,3 ms,
  y con el límite de 60 fps el uso de CPU es similar al de la GPU.
- `fontdue` decodifica todos los glifos de cada fuente al cargarla (~51 MB para Cascadia + Segoe UI + iconos).
  `ab_glyph` solo guarda los bytes del archivo y decodifica cada glifo la primera vez que se usa (~0,4 MB).
- Las fuentes de chino, japonés y coreano ocupan hasta 20 MB cada una: solo las carga un carácter de esas
  escrituras (`CJK_STEMS`).
- Los emojis a color (`emoji.rs`) se pintan desde la tabla `COLR` de la fuente: formas con degradados, unos 0,5 ms
  cada uno. La fuente de Windows ocupa 13 MB, así que se lee cuando sale un emoji nuevo y se suelta al acabar el
  frame. Las fuentes hechas de imágenes (Apple, Noto en muchos Linux) no están soportadas. Las combinaciones (tonos
  de piel, familias) se ven como emojis separados.
- La GPU queda como opción (`[renderer] backend = "gpu"`) para pantallas 4K o de alta frecuencia; si falla al
  iniciar, se vuelve automáticamente a CPU. Forzar API gráfica: `WGPU_BACKEND=dx12|vulkan|gl`.
- **Fondo transparente** (`[window] opacity`), solo por CPU: cada píxel lleva su opacidad y el sistema mezcla la
  ventana con lo que hay detrás. Lo que se pinta con el color de fondo del tema es fondo (`DrawCmd::Rect { base }`):
  reemplaza lo que hubiera debajo en vez de sumarse, así que un panel sobre el texto lo tapa sin quedar más opaco.
  `Painter::backdrop` hace lo mismo con otro color (los bloques con error) y `Painter::solid_rect`, lo contrario.
  Windows, X11 y Wayland quieren el color multiplicado por la opacidad; macOS, sin multiplicar. `softbuffer` lo
  permite en macOS y Wayland desde una versión aún sin publicar: por eso `Cargo.toml` apunta a un commit.

## Cómo añadir cosas

- **Una pieza de UI nueva** (bloques, explorador, paleta de comandos): un módulo en `lytra-term` con su layout
  y *hit testing* puros (testeados) y un `paint(&mut Painter)`, como `chrome.rs`.
- **Un backend de dibujo nuevo** (p. ej. Direct2D): implementar `draw(clear, opacity, cmds, cache)` junto a
  `cpu.rs`/`gpu.rs` y añadirlo al `enum Backend` de `renderer.rs`.
- **Un rasterizador de fuentes nativo** (DirectWrite, Core Text): se enchufa detrás de `FontSystem` en
  `lytra-ui-render/src/font.rs`.
- **Atajos configurables:** reemplazar la tabla de `keymap::shortcut` por una cargada de `lytra-term-config`.
