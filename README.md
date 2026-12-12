# Hjú Beat

DAW modular para Hjú System, escrito en Rust 2021 y egui. Los paneles se acoplan en una sola ventana: se pueden mover, apilar, redimensionar y cerrar con `×`; las teclas F5–F9 los vuelven a mostrar. El layout y los favoritos/recientes se guardan localmente.

## Ejecutar

```sh
cargo run
```

## Crear una canción

- **Channel Rack:** secuenciador de 16 pasos, con Kick, Closed Hat, Snare, Clap, Open Hat, Tom y Shaker de muestra.
- **Playlist:** cuatro patrones iniciales y botón `+ Pattern` para añadir hasta 4096; organiza sus clips en la línea de tiempo.
- **Piano Roll:** rejilla de tres octavas; crea notas con clic, ajusta su duración arrastrando el borde derecho y selecciona velocity/duración.
- **Teclado musical:** con Piano Roll enfocado, `A W S E D F T G Y H U J K` toca notas; `Z/X` cambia la octava. Al salir del panel, las teclas dejan de disparar notas.
- **Mixer:** inserts estrechos con fader vertical, perillas giratorias para Pan/Send y slots de efectos plegables.
- **Browser:** incluye los sonidos integrados, plugins detectados, recientes y favoritos.
- **Transporte:** Play/Stop, BPM, selector de patrón, guardar/cargar proyecto y exportación WAV PCM16 estéreo.

### Atajos

| Tecla | Acción |
|---|---|
| F1 | Ayuda de atajos |
| F5 / F6 / F7 / F8 / F9 | Mostrar u ocultar Playlist / Channel Rack / Piano Roll / Browser / Mixer |
| Space / Home | Reproducir / detener y volver al inicio |
| Ctrl+S / Ctrl+O / Ctrl+E | Guardar / abrir proyecto / exportar WAV |
| Ctrl+N | Crear patrón |
| Page Up / Page Down | Patrón anterior / siguiente |
| Z / X | Bajar / subir octava del teclado musical |

## Sonidos incluidos

El banco `assets/samples/hju-house-core` contiene siete muestras de batería CC0 del proyecto Octal Samples. La atribución, commit de origen y licencia están en `assets/samples/hju-house-core/LICENSE.md`. Cada canal dispara una nueva voz de muestra en cada paso, con hasta ocho voces por canal para permitir colas superpuestas.

## Arquitectura y estado

- `src/engine.rs`: salida CPAL y callback con comandos en ring buffers acotados; no usa mutex ni reserva memoria en el callback.
- `src/sequencer.rs`, `src/mixer.rs`: patrones, reloj, notas MIDI, clips y mezcla.
- `src/export.rs`: render offline WAV 48 kHz PCM16.
- `src/plugin_host.rs`: detección de rutas y listado de candidatos VST3/CLAP. La carga y procesamiento real de plugins aún no están implementados; el historial/favoritos describe la navegación, no la ejecución del plugin.
- `src/ui.rs`: escritorio egui_dock, transporte, Channel Rack, Piano Roll, Playlist, Mixer y Browser.

Surge XT es el plugin gratuito objetivo para una futura etapa de host CLAP. Este prototipo aún no instala plugins automáticamente.

## Comprobaciones

```sh
cargo test --workspace --offline
cargo build --workspace --offline
```
