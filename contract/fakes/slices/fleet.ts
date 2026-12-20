/**
 * Fakes the `fleet` slice's contract tests install. None on PATH: the fake hub and the fake InstaBox
 * CLI live in contract/fakes/fleet/ and reach the board through fleet.json and PIXEL_AGENTS_INSTABOX;
 * ssh is spawned by that fake, and gh runs only for a checkout the ledger lists, which the suite
 * never seeds.
 */
import type { SliceFakes } from '../../src/fakes.js';

export const fakes: SliceFakes = { programs: [] };
