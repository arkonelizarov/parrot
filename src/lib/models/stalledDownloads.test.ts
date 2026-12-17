import assert from "node:assert/strict";
import { makeStallWatch, STALL_AFTER_MS } from "./stalledDownloads";

const at = (downloaded: number, total = 100) => ({ downloaded, total });
const late = STALL_AFTER_MS;

// Never connected: nothing but the placeholder, or not even that.
let watch = makeStallWatch();
assert.deepEqual(watch({ a: at(0, 0), b: undefined }, 0), []);
assert.deepEqual(watch({ a: at(0, 0), b: undefined }, late - 1), []);
assert.deepEqual(watch({ a: at(0, 0), b: undefined }, late), ["a", "b"]);

// New bytes end the stall and restart the clock.
assert.deepEqual(watch({ a: at(5), b: undefined }, late + 1), ["b"]);
assert.deepEqual(watch({ a: at(5) }, 2 * late), []);
assert.deepEqual(watch({ a: at(5) }, 2 * late + 1), ["a"]);

// All the bytes are in: being checked, not stalled.
watch = makeStallWatch();
watch({ a: at(100) }, 0);
assert.deepEqual(watch({ a: at(100) }, 5 * late), []);

// A download that ended and started again gets a fresh clock.
watch = makeStallWatch();
watch({ a: at(5) }, 0);
watch({}, 1000);
assert.deepEqual(watch({ a: at(5) }, late), []);

console.log("stalledDownloads: all assertions passed");
