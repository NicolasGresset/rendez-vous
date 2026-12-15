// The browser tests are skipped only when nothing of the page changed (scripts/page-changed.sh, .github/workflows/ci.yml)
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const SCRIPT = fileURLToPath(new URL('../../scripts/page-changed.sh', import.meta.url));

test('the browser tests run unless only the engine, the middleware or the docs changed', t => {
    const cwd = fs.mkdtempSync(path.join(os.tmpdir(), 'page-changed-'));
    t.after(() => fs.rmSync(cwd, { recursive: true }));
    const git = (...args) => execFileSync('git', ['-c', 'user.name=test', '-c', 'user.email=test@example.com', ...args],
        { cwd, encoding: 'utf8' }).trim();
    const commit = (...files) => {
        for (const file of files) {
            fs.mkdirSync(path.dirname(path.join(cwd, file)), { recursive: true });
            fs.appendFileSync(path.join(cwd, file), 'a line\n');
        }
        git('add', '-A');
        git('commit', '-qm', 'test');
        return git('rev-parse', 'HEAD');
    };
    const changed = base => execFileSync(SCRIPT, [base], { cwd, encoding: 'utf8' }).trim();

    git('init', '-q');
    const first = commit('js/main.js', 'README.md');
    assert.equal(changed(first), 'false', 'nothing changed');
    const others = commit('engine/src/lib.rs', 'cities/toulouse.toml', 'middleware/main.go', 'docs/a.md', 'README.md', '.github/workflows/engine.yml');
    assert.equal(changed(first), 'false', 'the server side and the docs');
    const page = commit('js/main.js');
    assert.equal(changed(others), 'true', 'the page');
    commit('docs/b.md');
    assert.equal(changed(others), 'true', 'the docs after the page, since the last green commit');
    assert.equal(changed(page), 'false');
    const before = commit('new-folder/file');
    assert.equal(changed(page), 'true', 'a folder nobody listed');
    git('mv', 'js/main.js', 'docs/main.js');
    commit();
    assert.equal(changed(before), 'true', 'a file of the page moved away');
    assert.equal(changed(''), 'true', 'no green commit');
    assert.equal(changed('0'.repeat(40)), 'true', 'a commit unknown here');
});

test("the browsers' image is the version of Playwright installed", () => {
    const read = name => fs.readFileSync(new URL(`../../${name}`, import.meta.url), 'utf8');
    const { version } = JSON.parse(read('package-lock.json')).packages['node_modules/@playwright/test'];
    assert.ok(read('.github/workflows/ci.yml').includes(`mcr.microsoft.com/playwright:v${version}-noble@sha256:`), version);
});
