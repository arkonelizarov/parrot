/**
 * The parrot's head, y down: head, beak and eye, filled by the even-odd rule.
 * scripts/icons.swift reads this file too: keep the path on one line, with
 * absolute M, L, C and Z only.
 */
// prettier-ignore
export const PARROT_PATH = "M25 85L25 42C25 29.3 35.3 19 48 19C52 19 55.8 19.7 59.2 21.3C55.6 31.5 56.5 42 64 49.6C64.6 69 50 85 25 85Z M63.3 21.3C77.5 22.5 87.5 36 80 56C77.3 50.5 73 48 67.6 47.6C60.8 41 59.9 31 63.3 21.3Z M52 39C52 42.31 49.31 45 46 45C42.69 45 40 42.31 40 39C40 35.69 42.69 33 46 33C49.31 33 52 35.69 52 39Z";

/** The drawing's box: x, y, width, height. */
export const PARROT_BOX = { x: 25, y: 19, width: 57.5, height: 66 } as const;
