// The zones' walking times, from the engine's walks between places (scripts/zones-steps.js).
import assert from 'node:assert/strict';
import { test } from 'node:test';
import zones from '../../scripts/zones-steps.js';

const { walkingTimes, clusterPlaces, ZONE_WALK_S } = zones;

test('the engine\'s walks by id become times by index, within the places of a kind', () => {
    const places = [{ id: 'node/1' }, { id: 'node/2' }, { id: 'way/3' }];
    // node/9 is a place of another kind; way/3 reaches nothing
    const walks = { 'node/1': { 'node/2': 120, 'node/9': 30 }, 'node/2': { 'node/1': 125 }, 'node/9': { 'node/1': 30 } };
    const times = walkingTimes(places, walks);
    assert.deepEqual(times.map(m => [...m]), [[[1, 120]], [[0, 125]], []]);
    assert.deepEqual(clusterPlaces(places.length, times, ZONE_WALK_S), [[0, 1], [2]]);
});
