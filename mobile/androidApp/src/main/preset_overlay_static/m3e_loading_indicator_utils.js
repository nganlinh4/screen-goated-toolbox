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

class Point {
    constructor(x, y) {
        this.x = x;
        this.y = y;
    }
    rotate90() {
        return new Point(-this.y, this.x);
    }
    dotProduct(otherX, otherY) {
        if (otherX instanceof Point) {
            return this.x * otherX.x + this.y * otherX.y;
        }
        return this.x * otherX + this.y * otherY;
    }
    getDistance() {
        return Math.sqrt(this.x * this.x + this.y * this.y);
    }
    plus(other) {
        return new Point(this.x + other.x, this.y + other.y);
    }
    minus(other) {
        return new Point(this.x - other.x, this.y - other.y);
    }
    times(scalar) {
        return new Point(this.x * scalar, this.y * scalar);
    }
    clockwise(other) {
        return this.x * other.y - this.y * other.x >= 0;
    }
    add(other) { return this.plus(other); }
    subtract(other) { return this.minus(other); }
    scale(factor) { return this.times(factor); }
    getDirection() {
        const d = this.getDistance();
        return d > DistanceEpsilon ? this.scale(1 / d) : new Point(0, 0);
    }
    transformed(f) {
        const result = f(this.x, this.y);
        return new Point(result.x, result.y);
    }
    equals(other) {
        if (!other) return false;
        return Math.abs(this.x - other.x) < DistanceEpsilon && Math.abs(this.y - other.y) < DistanceEpsilon;
    }
}
function distance(x, y) {
    return Math.sqrt(x * x + y * y);
}
function distanceSquared(x, y) {
    return x * x + y * y;
}
function directionVector(x, y) {
    if (arguments.length === 2) {
        const d = distance(x, y);
        if (d <= 0) {
            throw new Error("Required distance greater than zero");
        }
        return new Point(x / d, y / d);
    }
    const angleRadians = x;
    return new Point(Math.cos(angleRadians), Math.sin(angleRadians));
}
const Zero = new Point(0, 0);
function radialToCartesian(radius, angleRadians, center = Zero) {
    return directionVector(angleRadians).times(radius).plus(center);
}
const DistanceEpsilon = 1e-4;
const AngleEpsilon = 1e-6;
const RelaxedDistanceEpsilon = 5e-3;
const FloatPi = Math.PI;
const TwoPi = 2 * Math.PI;
function square(x) {
    return x * x;
}
function interpolate(start, stop, fraction) {
    return (1 - fraction) * start + fraction * stop;
}
function positiveModulo(num, mod) {
    return ((num % mod) + mod) % mod;
}
function collinearIsh(aX, aY, bX, bY, cX, cY, tolerance = DistanceEpsilon) {
    const ab = new Point(bX - aX, bY - aY).rotate90();
    const ac = new Point(cX - aX, cY - aY);
    const dotProduct = Math.abs(ab.dotProduct(ac));
    const relativeTolerance = tolerance * ab.getDistance() * ac.getDistance();
    return dotProduct < tolerance || dotProduct < relativeTolerance;
}
function convex(previous, current, next) {
    return current.minus(previous).clockwise(next.minus(current));
}
function findMinimum(v0, v1, tolerance = 1e-3, f) {
    let a = v0;
    let b = v1;
    while (b - a > tolerance) {
        const c1 = (2 * a + b) / 3;
        const c2 = (2 * b + a) / 3;
        if (f(c1) < f(c2)) {
            b = c2;
        } else {
            a = c1;
        }
    }
    return (a + b) / 2;
}
const DEBUG = false;
function debugLog(tag, messageFactory) {
    if (DEBUG) {
        console.log(`${tag}: ${messageFactory()}`);
    }
}
