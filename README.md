# Hjú Beat

Base modular para Hjú System en Rust 2021.

## Ejecutar

```sh
cargo run
```

Incluye una ventana eframe con Channel Rack de 16 pasos, transporte/BPM, inserts de mixer, piano roll mínimo y descubrimiento de plugins. El callback CPAL sintetiza tonos de prueba según pasos activos. `midir`, `fundsp` y `hound` dejan preparadas las dependencias para MIDI, DSP y WAV.

Los cambios de pasos y los faders de inserts/master se envían al motor por un ring buffer acotado. Hay cuatro patrones editables y el patrón seleccionado se puede exportar como WAV estéreo PCM16 a 48 kHz con `Export pattern to WAV`; se escribe `hju-beat-export.wav` en el directorio actual. Las comprobaciones básicas de secuenciación, paneo y exportación se ejecutan con `cargo test --workspace`; la compilación se comprueba con `cargo check --workspace`.

Las sesiones se guardan y abren como JSON versionado con BPM, canales, cuatro patrones, notas del piano roll y estado del mixer. El campo `Project file` acepta una ruta relativa o absoluta y el botón `Load` rechaza archivos de versiones o tamaños incompatibles sin aplicar datos inválidos al motor. Las notas C4 agregadas en el piano roll disparan voces polifónicas preasignadas al reproducir y también se incluyen en el WAV exportado.

Al iniciar, Hjú Beat intenta abrir el primer puerto MIDI de entrada disponible. Los eventos Note On/Off pasan al audio mediante una segunda cola acotada y activan voces en vivo; el callback no espera al dispositivo MIDI ni adquiere locks. El estado de conexión se muestra en la interfaz.

## Estructura

- `src/engine.rs`: salida CPAL, estado de render propio y comandos por ring buffer acotado.
- `src/sequencer.rs`: reloj, patrones, canales, clips y notas.
- `src/mixer.rs`: tracks, pan/gain y slots de efectos.
- `src/plugin_host.rs`: búsqueda de rutas y límite de vida del módulo dinámico.
- `src/ui.rs`, `src/main.rs`: interfaz y entrada de aplicación.

El escaneo reconoce candidatos, pero no implica compatibilidad VST/CLAP: falta integrar adaptadores ABI propios para factory, ciclo de vida, eventos y procesamiento seguro de esos formatos. El motor inicial requiere salida f32 y aún no conecta los controles de UI al hilo de audio.
