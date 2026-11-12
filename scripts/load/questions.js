// questions.js - The questions of the load test (middleware/cmd/loadtest, docs/architecture.md § Load test): the 10
// evaluation groups (scripts/eval/cases.js) x 3 mode configurations x 4 place types, as request bodies of
// POST /v1/proposals, shuffled with a fixed seed so that consecutive requests mix the place types and groups.
//
//   node scripts/load/questions.js 2026-11-17T19:00 > questions.json
//
// The meeting time must be to come and within the timetable imported on the server.

import { CASES, CONFIGS } from '../eval/cases.js';

const meetingTime = process.argv[2];
if (!/^\d{4}-\d{2}-\d{2}T\d{2}:(00|15|30|45)$/.test(meetingTime || '')) {
    console.error('usage: node scripts/load/questions.js YYYY-MM-DDTHH:MM (quarter hours)');
    process.exit(1);
}

const questions = [];
for (const group of CASES) {
    for (const config of Object.values(CONFIGS)) {
        for (const placeType of ['station', 'bar', 'cafe', 'restaurant']) {
            questions.push({ meetingTime, placeType, participants: group.points.map(({ lat, lon, people }, i) =>
                ({ lat, lon, modes: config.modes(i), people })) });
        }
    }
}

// Fisher-Yates with a small linear congruential generator: the same order on every run
let seed = 42;
const random = () => (seed = (seed * 1103515245 + 12345) % 2 ** 31) / 2 ** 31;
for (let i = questions.length - 1; i > 0; i--) {
    const j = Math.floor(random() * (i + 1));
    [questions[i], questions[j]] = [questions[j], questions[i]];
}

process.stdout.write(`${JSON.stringify(questions)}\n`);
