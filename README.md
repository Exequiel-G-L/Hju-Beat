# Hjú Beat

DAW modular para Hjú System, escrito en Rust 2021. Esta etapa implementa un primer espacio de trabajo oscuro con navegación de módulos para Playlist, Channel Rack, Piano Roll y Mixer.

## Ejecutar

```sh
cargo run
```

La ventana se inicia a 1360 × 860 px. Atajos: F5 Playlist, F6 Channel Rack, F7 Piano Roll y F9 Mixer.

## Crear una canción

- **Channel Rack:** cuatro patrones con canales Kick/Hat y secuenciador de 16 pasos.
- **Playlist:** organiza clips de patrones en una rejilla de 16 compases.
- **Piano Roll:** rejilla de tres octavas; crea y elimina notas por clic, selecciona velocidad y duración.
- **Mixer:** controles de ganancia/pan para cada insert y slots de efectos.
- **Transporte:** Play/Stop, BPM, guardado/carga de proyecto y exportación WAV PCM16 estéreo.

La UI separa herramientas por espacios de trabajo y utiliza un browser lateral para contenidos del proyecto y candidatos de plugins. El comportamiento toma como referencia conceptos del flujo de FL Studio (patrones del Channel Rack organizados como clips de Playlist y herramientas independientes para Piano Roll y Mixer), con estilos y componentes propios.

## Arquitectura y límites actuales

- `src/engine.rs`: salida CPAL; callback sin mutex y comandos en ring buffers acotados.
- `src/sequencer.rs`, `src/mixer.rs`: patrones, reloj, notas MIDI, clips y mezcla.
- `src/export.rs`: render offline WAV 48 kHz PCM16.
- `src/plugin_host.rs`: escaneo de candidatos y carga dinámica; todavía no implementa la ABI para instanciar/procesar plugins VST3/CLAP.
- `src/ui.rs`: espacios de trabajo y controles egui.

Los controles Sampler/Instrument y las categorías del Browser son placeholders visuales por ahora; el sintetizador de prueba actual produce tonos simples. La siguiente etapa debe conectar instrumentos internos reales y procesamiento de efectos antes de habilitar plugins de terceros.

## Comprobaciones

```sh
cargo test --workspace --offline
cargo build --workspace --offline
```
