import { describe, expect, it } from 'vitest';
import { rebaseSegmentEdit } from '@/lib/segmentEditRebase';
import type { VideoSegment } from '@/types/video';

const text = (id: string, startTime: number, label = id) =>
  ({ id, startTime, endTime: startTime + 1, text: label }) as unknown as VideoSegment['textSegments'][number];
const segment = (textSegments: VideoSegment['textSegments'], trimEnd = 10) =>
  ({ trimStart: 0, trimEnd, zoomKeyframes: [], textSegments }) as VideoSegment;

describe('rebaseSegmentEdit', () => {
  it('keeps untouched fields from the current segment and the user change on top', () => {
    const base = segment([text('a', 0)]);
    const edited = { ...base, textSegments: [{ ...base.textSegments[0], text: 'typed' }] };
    const current = { ...base, trimEnd: 8 };
    expect(rebaseSegmentEdit(base, edited, current)).toMatchObject({ trimEnd: 8, textSegments: [{ id: 'a', text: 'typed' }] });
  });

  it('merges per item: concurrent item changes, user additions in place, and user deletions', () => {
    const base = segment([text('a', 0), text('b', 2), text('c', 4)]);
    const edited = { ...base, textSegments: [base.textSegments[0], text('new', 1), base.textSegments[1]] };
    const current = { ...base, textSegments: [{ ...base.textSegments[0], startTime: 0.5 }, ...base.textSegments.slice(1), text('d', 6)] };
    expect(rebaseSegmentEdit(base, edited, current).textSegments.map((item) => [item.id, item.startTime]))
      .toEqual([['a', 0.5], ['new', 1], ['b', 2], ['d', 6]]);
  });

  it('lets the user win a direct conflict on the same field', () => {
    const base = segment([text('a', 0)]);
    const edited = { ...base, textSegments: [{ ...base.textSegments[0], text: 'mine' }] };
    const current = { ...base, textSegments: [{ ...base.textSegments[0], text: 'theirs', startTime: 3 }] };
    expect(rebaseSegmentEdit(base, edited, current).textSegments[0]).toMatchObject({ text: 'mine', startTime: 3 });
  });
});
