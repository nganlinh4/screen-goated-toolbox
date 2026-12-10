/*
 * Copyright 2023 The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *      http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

function progressInRange(progress, progressFrom, progressTo) {
    if (progressTo >= progressFrom) {
        return progress >= progressFrom && progress <= progressTo;
    } else {
        return progress >= progressFrom || progress <= progressTo;
    }
}
function linearMap(xValues, yValues, x) {
    if (isNaN(x) || !xValues || !yValues || xValues.length === 0 || yValues.length === 0) {
        console.error(`❌ linearMap: Invalid input - x=${x}, xValues=${xValues}, yValues=${yValues}`);
        return 0; // Return safe default
    }
    if (xValues.some(isNaN) || yValues.some(isNaN)) {
        console.error(`❌ linearMap: NaN values in arrays - xValues=${xValues}, yValues=${yValues}`);
        return 0; // Return safe default
    }
    if (x < 0 || x > 1) {
        if (x < -DistanceEpsilon || x > 1 + DistanceEpsilon) {
            throw new Error(`Invalid progress: ${x}`);
        }
        x = Math.max(0, Math.min(1, x));
    }
    let segmentStartIndex = -1;
    for (let i = 0; i < xValues.length; i++) {
        if (progressInRange(x, xValues[i], xValues[(i + 1) % xValues.length])) {
            segmentStartIndex = i;
            break;
        }
    }
    if (segmentStartIndex === -1) {
        let minDist = Infinity;
        for (let i = 0; i < xValues.length; i++) {
            const dist = progressDistance(x, xValues[i]);
            if (dist < minDist) {
                minDist = dist;
                segmentStartIndex = i;
            }
        }
    }
    const segmentEndIndex = (segmentStartIndex + 1) % xValues.length;
    const segmentSizeX = positiveModulo(xValues[segmentEndIndex] - xValues[segmentStartIndex], 1);
    const segmentSizeY = positiveModulo(yValues[segmentEndIndex] - yValues[segmentStartIndex], 1);
    const positionInSegment = (segmentSizeX < 0.001) ?
        0.5 :
        positiveModulo(x - xValues[segmentStartIndex], 1) / segmentSizeX;
    return positiveModulo(yValues[segmentStartIndex] + segmentSizeY * positionInSegment, 1);
}
class DoubleMapper {
    #sourceValues;
    #targetValues;
    constructor(...mappings) {
        this.#sourceValues = new Array(mappings.length);
        this.#targetValues = new Array(mappings.length);
        for (let i = 0; i < mappings.length; i++) {
            this.#sourceValues[i] = mappings[i].first;
            this.#targetValues[i] = mappings[i].second;
        }
        validateProgress(this.#sourceValues);
        validateProgress(this.#targetValues);
    }
    map(x) {
        return linearMap(this.#sourceValues, this.#targetValues, x);
    }
    mapBack(x) {
        return linearMap(this.#targetValues, this.#sourceValues, x);
    }
    static Identity = new DoubleMapper({
        first: 0,
        second: 0
    }, {
        first: 0.5,
        second: 0.5
    }, );
}
function validateProgress(p) {
    if (p.length === 0) return;
    let prev = p[p.length - 1];
    let wraps = 0;
    for (let i = 0; i < p.length; i++) {
        const curr = p[i];
        if (curr < 0 || curr >= 1) {
            throw new Error(`FloatMapping - Progress outside of range: ${p.join(', ')}`);
        }
        if (progressDistance(curr, prev) <= DistanceEpsilon) {
            throw new Error(`FloatMapping - Progress repeats a value: ${p.join(', ')}`);
        }
        if (curr < prev) {
            wraps++;
            if (wraps > 1) {
                throw new Error(`FloatMapping - Progress wraps more than once: ${p.join(', ')}`);
            }
        }
        prev = curr;
    }
}
function progressDistance(p1, p2) {
    const d = Math.abs(p1 - p2);
    return Math.min(d, 1 - d);
}
