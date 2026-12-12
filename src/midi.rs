//! Non-blocking MIDI input bridge into the audio thread's bounded event queue.
use crate::engine::{MidiEventProducer, MidiInputEvent};
use midir::{Ignore, MidiInput};
use ringbuf::traits::Producer;

pub struct MidiInputConnection {
    _connection: midir::MidiInputConnection<()>,
    pub device_name: String,
}

impl MidiInputConnection {
    pub fn connect_first(mut sender: MidiEventProducer) -> Result<Self, String> {
        let mut input = MidiInput::new("Hju Beat MIDI").map_err(|e| e.to_string())?;
        input.ignore(Ignore::None);
        let port = input
            .ports()
            .into_iter()
            .next()
            .ok_or_else(|| "no MIDI input ports found".to_owned())?;
        let device_name = input.port_name(&port).map_err(|e| e.to_string())?;
        let connection = input
            .connect(
                &port,
                "Hju Beat input",
                move |_timestamp, bytes, _| {
                    if let Some(event) = decode_note_event(bytes) {
                        let _ = sender.try_push(event);
                    }
                },
                (),
            )
            .map_err(|e| e.to_string())?;
        Ok(Self {
            _connection: connection,
            device_name,
        })
    }
}

fn decode_note_event(bytes: &[u8]) -> Option<MidiInputEvent> {
    if bytes.len() < 3 {
        return None;
    }
    let status = bytes[0];
    match status & 0xf0 {
        0x80 | 0x90 => Some(MidiInputEvent {
            status,
            pitch: bytes[1] & 0x7f,
            velocity: bytes[2] & 0x7f,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_note_on_and_note_off_from_any_midi_channel() {
        let on = decode_note_event(&[0x93, 60, 110]).unwrap();
        assert_eq!((on.status & 0xf0, on.pitch, on.velocity), (0x90, 60, 110));
        let off = decode_note_event(&[0x82, 60, 0]).unwrap();
        assert_eq!((off.status & 0xf0, off.pitch, off.velocity), (0x80, 60, 0));
        assert!(decode_note_event(&[0xb0, 64, 127]).is_none());
        assert!(decode_note_event(&[0x90, 60]).is_none());
    }
}
