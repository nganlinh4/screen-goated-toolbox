/** The ready-made styles and the ink each one comes in. */

export interface Style {
  readonly name: string;
  readonly ink: string;
}

export const STYLES: readonly Style[] = [
  { name: 'Bossa Nova', ink: '#0B8A7A' },
  { name: 'Lo-fi', ink: '#E0315F' },
  { name: 'Lush Strings', ink: '#F4AE1B' },
  { name: 'Trip Hop', ink: '#3A35B8' },
  { name: 'Chillwave', ink: '#2E9BE6' },
  { name: 'Funk', ink: '#FF6B2C' },
  { name: 'City Pop', ink: '#F58AB4' },
  { name: 'Drum and Bass', ink: '#7A2FC0' },
  { name: 'Neo Soul', ink: '#B5482A' },
  { name: 'Shoegaze', ink: '#8FA8F0' },
  { name: 'Chiptune', ink: '#57B32C' },
  { name: 'Post Punk', ink: '#C4161C' },
  { name: 'K Pop', ink: '#FF4FA0' },
  { name: 'Phonk', ink: '#5B1A6E' },
  { name: 'Dubstep', ink: '#00A7A0' },
  { name: 'Sparkling Arpeggios', ink: '#FFC93C' },
  { name: 'Staccato Rhythms', ink: '#E8752A' },
  { name: 'Punchy Kick', ink: '#D42A4C' },
  { name: 'Thrash', ink: '#8C1020' },
  { name: 'Baile Funk', ink: '#12A150' },
  { name: 'Vietnamese Military March', ink: '#D9261C' },
  { name: 'Vinahouse Vietnamese EDM', ink: '#B01FD0' },
];

/** Every style somebody writes gets an ink of its own, the same one each time. */
export function inkFor(name: string): string {
  const known = STYLES.find(style => style.name.toLowerCase() === name.trim().toLowerCase());
  if (known) return known.ink;
  let sum = 7;
  for (const letter of name.trim().toLowerCase()) sum = (sum * 31 + letter.codePointAt(0)!) >>> 0;
  return STYLES[sum % STYLES.length].ink;
}

export type Rgb = readonly [number, number, number];

export function rgb(hex: string): Rgb {
  const value = parseInt(hex.slice(1), 16);
  return [(value >> 16) / 255, ((value >> 8) & 255) / 255, (value & 255) / 255];
}

/** Dark letters on bright ink, white ones on everything else. */
export function lettersOn(ink: Rgb): Rgb {
  const [r, g, b] = ink.map(part => part <= 0.04045 ? part / 12.92 : ((part + 0.055) / 1.055) ** 2.4);
  return 0.2126 * r + 0.7152 * g + 0.0722 * b > 0.30 ? [0.10, 0.08, 0.28] : [1, 1, 1];
}
