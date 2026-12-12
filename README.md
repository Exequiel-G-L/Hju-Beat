# Hjú Beat

DAW modular para Hjú System, escrito en Rust 2021 y egui. La interfaz usa paneles acoplables en una sola ventana para organizar la Playlist, Piano Roll, Channel Rack, Mixer y Browser.

## Ejecutar

```sh
cargo run
```

La ventana inicia a 1360 × 860 px. Atajos para enfocar los paneles: F5 Playlist, F6 Channel Rack, F7 Piano Roll y F9 Mixer. Arrastra las pestañas para moverlas, apilarlas y redimensionar divisiones; guarda y restaura la disposición con `Save layout` y `Reset layout`. El último layout también se guarda al salir en `hju-beat-layout.json`.

## Crear una canción

- **Channel Rack:** cuatro patrones con canales Kick/Hat y secuenciador de 16 pasos.
- **Playlist:** organiza clips de patrones en una rejilla de 16 compases.
- **Piano Roll:** rejilla de tres octavas; crea y elimina notas, selecciona velocidad y duración.
- **Mixer:** controles de ganancia/pan por insert y slots de efectos.
- **Transporte:** Play/Stop, BPM, patrón, guardado/carga de proyecto y exportación WAV PCM16 estéreo.

El flujo toma como referencia el Channel Rack por patrones y su organización en clips de Playlist, con herramientas que se pueden mover y acoplar dentro del escritorio. El logo de Hjú Beat se encuentra en `assets/brand`.

## Arquitectura y límites actuales

- `src/engine.rs`: salida CPAL, callback sin mutex y comandos en ring buffers acotados.
- `src/sequencer.rs`, `src/mixer.rs`: patrones, reloj, notas MIDI, clips y mezcla.
- `src/export.rs`: render offline WAV 48 kHz PCM16.
- `src/plugin_host.rs`: escaneo y carga dinámica; aún no instancia/procesa VST3/CLAP.
- `src/ui.rs`: Browser y paneles del DAW en layout egui_dock serializable.

Sampler, instrumentos y efectos siguen en desarrollo; el sintetizador actual produce tonos de prueba. Surge XT es el primer plugin objetivo, pero su instalación y carga quedan para cuando el host CLAP procese audio de forma segura.

## Comprobaciones

```sh
cargo test --workspace --offline
cargo build --workspace --offline
```
