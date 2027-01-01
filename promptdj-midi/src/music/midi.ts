/** Listens to the knobs of every connected MIDI controller. */

export interface Knob { number: number; value: number }

export class Midi {
  private access: MIDIAccess | null = null;

  constructor(private readonly turned: (knob: Knob) => void, private readonly changed: (devices: string[]) => void) {}

  static get possible(): boolean { return typeof navigator.requestMIDIAccess === 'function'; }

  /** Asks Windows for the controllers. Later ones join by themselves. */
  async connect(): Promise<string[]> {
    if (!this.access) {
      this.access = await navigator.requestMIDIAccess({ sysex: false });
      this.access.onstatechange = () => this.changed(this.wire());
    }
    return this.wire();
  }

  private wire(): string[] {
    const inputs = [...this.access!.inputs.values()].filter(input => input.state === 'connected');
    for (const input of inputs) {
      input.onmidimessage = ({ data }) => {
        const knob = data && readKnob(data);
        if (knob) this.turned(knob);
      };
    }
    return inputs.map(input => input.name ?? input.id);
  }
}

/** A control change is the only message that matters here. */
export function readKnob(data: Uint8Array): Knob | null {
  if (data.length < 3 || (data[0] & 0xf0) !== 0xb0) return null;
  // Every channel has its own set of knobs.
  return { number: (data[0] & 0x0f) * 128 + data[1], value: data[2] / 127 };
}
