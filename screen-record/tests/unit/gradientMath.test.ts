import { expect, it } from "vitest";
import { linearToSrgbByte } from "@/lib/renderer/gradientMath";

function referenceByte(value: number) {
  const encoded = value <= 0.0031308
    ? value * 12.92
    : 1.055 * Math.pow(value, 1 / 2.4) - 0.055;
  return Math.round(Math.max(0, Math.min(1, encoded)) * 255);
}

it("matches the sRGB transfer at every byte boundary, including the linear toe", () => {
  const values = [-1, 0, 0.0031308, 1, 2];
  for (let code = 0; code < 255; code++) {
    const midpoint = (code + 0.5) / 255;
    const boundary = midpoint <= 0.04045
      ? midpoint / 12.92
      : Math.pow((midpoint + 0.055) / 1.055, 2.4);
    values.push(boundary - Number.EPSILON, boundary, boundary + Number.EPSILON);
  }
  for (let i = 0; i <= 65535; i++) values.push(i / 65535);
  expect(values.find(value => linearToSrgbByte(value) !== referenceByte(value))).toBeUndefined();
});
