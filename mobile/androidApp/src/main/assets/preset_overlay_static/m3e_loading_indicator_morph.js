/*
 * Copyright 2022 The Android Open Source Project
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

class Morph {
    #start;
    #end;
    #morphMatch;
    constructor(start, end) {
        this.#start = start;
        this.#end = end;
        this.#morphMatch = Morph.match(start, end);
    }
    get morphMatch() {
        return this.#morphMatch;
    }
    bounds(progress) {
        if (this.#morphMatch.length === 0) {
            return [0, 0, 0, 0];
        }
        let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
        for (const pair of this.#morphMatch) {
            const points = new Float32Array(8);
            for (let j = 0; j < 8; j++) {
                points[j] = interpolate(pair.first.points[j], pair.second.points[j], progress);
            }
            for (let i = 0; i < 8; i += 2) {
                const x = points[i];
                const y = points[i + 1];
                minX = Math.min(minX, x);
                maxX = Math.max(maxX, x);
                minY = Math.min(minY, y);
                maxY = Math.max(maxY, y);
            }
        }
        const bounds = [minX, minY, maxX, maxY];
        bounds[3] = Math.max(maxY, bounds[3]);
        return bounds;
    }
    asCubics(progress) {
        const result = [];
        if (this.#morphMatch.length === 0) {
            return result;
        }
        let firstCubic = null;
        let lastCubic = null;
        for (let i = 0; i < this.#morphMatch.length; i++) {
            const pair = this.#morphMatch[i];
            const points = new Float32Array(8);
            for (let j = 0; j < 8; j++) {
                points[j] = interpolate(pair.first.points[j], pair.second.points[j], progress);
            }
            const cubic = new Cubic(points);
            if (firstCubic === null) {
                firstCubic = cubic;
            }
            if (lastCubic !== null) {
                result.push(lastCubic);
            }
            lastCubic = cubic;
        }
        if (lastCubic !== null && firstCubic !== null) {
            result.push(
                createCubic(
                    lastCubic.anchor0X,
                    lastCubic.anchor0Y,
                    lastCubic.control0X,
                    lastCubic.control0Y,
                    lastCubic.control1X,
                    lastCubic.control1Y,
                    firstCubic.anchor0X,
                    firstCubic.anchor0Y
                )
            );
        }
        return result;
    }
    forEachCubic(progress, callback, mutableCubic = new MutableCubic()) {
        for (let i = 0; i < this.#morphMatch.length; i++) {
            const pair = this.#morphMatch[i];
            mutableCubic.interpolate(pair.first, pair.second, progress);
            callback(mutableCubic);
        }
    }
    static match(p1, p2) {
        const measuredPolygon1 = MeasuredPolygon.measurePolygon(new LengthMeasurer(), p1);
        const measuredPolygon2 = MeasuredPolygon.measurePolygon(new LengthMeasurer(), p2);
        const features1 = measuredPolygon1.features;
        const features2 = measuredPolygon2.features;
        const doubleMapper = featureMapper(features1, features2);
        const polygon2CutPoint = doubleMapper.map(0);
        if (DEBUG) debugLog(LOG_TAG, `polygon2CutPoint = ${polygon2CutPoint}`);
        const bs1 = measuredPolygon1;
        const bs2 = measuredPolygon2.cutAndShift(polygon2CutPoint);
        if (DEBUG) {
            for (let index = 0; index < bs1.size; index++) {
                const b1 = bs1.get(index);
                debugLog(LOG_TAG, `bs1[${index}] = ${b1.startOutlineProgress} .. ${b1.endOutlineProgress}`);
            }
            for (let index = 0; index < bs2.size; index++) {
                const b2 = bs2.get(index);
                debugLog(LOG_TAG, `bs2[${index}] = ${b2.startOutlineProgress} .. ${b2.endOutlineProgress}`);
            }
        }
        const ret = [];
        let i1 = 0;
        let i2 = 0;
        let b1 = bs1.get(i1++);
        let b2 = bs2.get(i2++);
        while (b1 && b2) {
            const b1a = (i1 === bs1.size) ? 1.0 : b1.endOutlineProgress;
            const b2a = (i2 === bs2.size) ? 1.0 :
                doubleMapper.mapBack(
                    positiveModulo(b2.endOutlineProgress + polygon2CutPoint, 1.0)
                );
            const minb = Math.min(b1a, b2a);
            if (DEBUG) debugLog(LOG_TAG, `${b1a} ${b2a} | ${minb}`);
            let seg1, newb1;
            if (b1a > minb + AngleEpsilon) {
                if (DEBUG) debugLog(LOG_TAG, "Cut 1");
                [seg1, newb1] = b1.cutAtProgress(minb);
            } else {
                seg1 = b1;
                newb1 = bs1.get(i1++);
            }
            let seg2, newb2;
            if (b2a > minb + AngleEpsilon) {
                if (DEBUG) debugLog(LOG_TAG, "Cut 2");
                [seg2, newb2] = b2.cutAtProgress(
                    positiveModulo(doubleMapper.map(minb) - polygon2CutPoint, 1.0)
                );
            } else {
                seg2 = b2;
                newb2 = bs2.get(i2++);
            }
            ret.push({ first: seg1.cubic, second: seg2.cubic });
            b1 = newb1;
            b2 = newb2;
        }
        return ret;
    }
}

window.RoundedPolygon=RoundedPolygon;window.Morph=Morph;
