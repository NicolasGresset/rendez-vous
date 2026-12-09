// geocode-compare.js - Compares the two IGN Géoplateforme endpoints that can suggest addresses while
// they are typed: /completion (what the page calls, js/geocode.js) and /search with autocomplete.
// Each case is a text typed letter by letter, as someone filling an address field, and the result
// they expect; every prefix of 3 characters or more is sent to both endpoints (the page waits for a
// 250 ms pause, so it sends fewer: this is the worst case for a fast typist), and the script shows
// at which letters the expected result is among the 6 suggestions the page shows.
// Usage: node scripts/geocode-compare.js            all the cases below
//        node scripts/geocode-compare.js "text" …    both endpoints' suggestions for these texts

const SHOWN = 6;
const MIN_QUERY_LENGTH = 3; // as js/autocomplete.js
const CAPITOLE = { lat: 43.6045, lon: 1.4440 };

// [what is typed, regex the expected suggestion's normalized label must match (see normalize)]
const CASES = [
    // Addresses with a house number, typed as people do: lower case, no accents, abbreviations
    ['4 place guy hersant', /^4 place guy hersant .*toulouse/],
    ['12 rue alsace lorraine', /^12 rue d alsace lorraine .*toulouse/],
    ['25 rue de metz', /^25 rue de metz .*toulouse/],
    // The national address base has no number on the allées: the street is the right suggestion
    ['3 allees jean jaures', /^(3 )?allees jean jaures .*toulouse/],
    ['10 rue des filatiers', /^10 rue des filatiers .*toulouse/],
    ['8 boulevard lazare carnot', /^8 boulevard lazare carnot .*toulouse/],
    ['15 av de la gloire', /^15 avenue de la gloire .*toulouse/],
    ['2 bd de strasbourg', /^2 boulevard de strasbourg .*toulouse/],
    ['118 route d espagne', /^118 route d espagne .*toulouse/],
    ['20 rue du taur', /^20 rue du taur .*toulouse/],
    ['10 rue gabriel peri', /^10 rue gabriel peri .*toulouse/],
    ['9 rue saint rome', /^9 rue saint rome .*toulouse/],
    ['30 avenue de muret', /^30 avenue de muret .*toulouse/],
    ['33 avenue jean rieux', /^33 avenue jean rieux .*toulouse/],
    ['5 rue de la pomme', /^5 rue de la pomme .*toulouse/],
    // Streets without a number
    ['place guy hersant', /^place guy hersant .*toulouse/],
    ['rue de metz', /^rue de metz .*toulouse/],
    ['place saint pierre', /^place saint pierre .*toulouse/],
    ['avenue de grande bretagne', /^avenue de grande bretagne .*toulouse/],
    ['rue bayard', /^rue (de )?bayard .*toulouse/],
    ['boulevard de suisse', /^boulevard de suisse .*toulouse/],
    ['place esquirol', /esquirol .*toulouse/],
    ['place wilson', /wilson .*toulouse/],
    ['rue du general de gaulle colomiers', /general de gaulle .*colomiers/],
    // Places
    ['gare matabiau', /^gare matabiau/],
    ['hopital purpan', /^hopital purpan/],
    ['universite paul sabatier', /^universite paul sabatier/],
    ['stade ernest wallon', /^stade ernest wallon/],
    ['cite de l espace', /^cite de l espace/],
    ['aeroport toulouse blagnac', /aeroport de toulouse blagnac/],
    ['jardin des plantes', /jardin des plantes .*toulouse/],
    ['basilique saint sernin', /basilique saint sernin/],
    ['musee des augustins', /musee des augustins/],
    ['prairie des filtres', /prairie des filtres/],
    ['halle aux grains', /halle aux grains .*toulouse/],
    ['oncopole', /oncopole/],
    ['lycee pierre de fermat', /lycee pierre de fermat/],
    // Communes
    ['colomiers', /^colomiers/],
    ['blagnac', /^blagnac/],
    ['ramonville saint agne', /^ramonville saint agne/],
    ['castanet tolosan', /^castanet tolosan/],
];

// Lower case, no accents, apostrophes, hyphens and commas as spaces
const normalize = text => text.normalize('NFD').replace(/[̀-ͯ]/g, '').toLowerCase()
    .replace(/[^a-z0-9]+/g, ' ').trim();

// Labels as the page would show them: an address's full text, a place's name, then its city
const ENDPOINTS = {
    completion: {
        url: text => `https://data.geopf.fr/geocodage/completion/?${new URLSearchParams({
            text, terr: '31', type: 'StreetAddress,PositionOfInterest', maximumResponses: SHOWN,
            lonlat: `${CAPITOLE.lon},${CAPITOLE.lat}`,
        })}`,
        labels: body => (body.results || []).map(r => r.fulltext),
    },
    search: {
        url: text => `https://data.geopf.fr/geocodage/search?${new URLSearchParams({
            q: text, index: 'address,poi', depcode: '31', limit: SHOWN, autocomplete: 1,
            lat: CAPITOLE.lat, lon: CAPITOLE.lon,
        })}`,
        labels: body => (body.features || []).map(({ properties: p }) => p._type === 'poi'
            ? `${p.toponym}, ${[p.city].flat()[0] ?? ''} (${[p.category].flat()[0] ?? ''})`
            : p.label),
    },
};

const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));

// The endpoint's labels for a text; waits and retries when its rate limit is reached (HTTP 429) or
// when it fails on its side (5xx, such as a 504 seen once in a run)
async function suggest(endpoint, text) {
    for (let attempt = 0; attempt < 5; attempt++) {
        const res = await fetch(ENDPOINTS[endpoint].url(text));
        if (res.status === 429 || res.status >= 500) {
            await sleep(1000 * (Number(res.headers.get('retry-after')) || 5));
            continue;
        }
        if (!res.ok) throw new Error(`${endpoint} "${text}": HTTP ${res.status}`);
        return ENDPOINTS[endpoint].labels(await res.json());
    }
    throw new Error(`${endpoint} "${text}": no answer after 5 attempts`);
}

// One mark per typed character: the suggestions after that character contain the expected result
// at rank 1 (1), at rank 2 to 6 (+), or not (.); nothing is asked below 3 characters (space)
async function typeCase(endpoint, text, expected) {
    let marks = ' '.repeat(MIN_QUERY_LENGTH - 1);
    for (let end = MIN_QUERY_LENGTH; end <= text.length; end++) {
        if (text[end - 1] === ' ') { marks += ' '; continue; } // a trailing space changes nothing
        const rank = (await suggest(endpoint, text.slice(0, end))).findIndex(l => expected.test(normalize(l)));
        marks += rank === 0 ? '1' : rank > 0 ? '+' : '.';
    }
    return marks;
}

// Characters typed until the expected result shows and stays, null if it is not there at the end
const typedUntilStable = marks => /[1+]$/.test(marks) ? marks.search(/[1+]*$/) + 1 : null;

async function compareCases() {
    console.log('Each line: one mark per typed character; 1 = expected suggestion first, + = among the 6, . = absent\n');
    const totals = Object.fromEntries(Object.keys(ENDPOINTS).map(e => [e, { found: 0, asked: 0, stable: [], missed: [] }]));
    for (const [text, expected] of CASES) {
        console.log(`             ${text}`);
        for (const endpoint of Object.keys(ENDPOINTS)) {
            const marks = await typeCase(endpoint, text, expected);
            console.log(`  ${endpoint.padEnd(10)} ${marks}`);
            const t = totals[endpoint];
            t.found += (marks.match(/[1+]/g) || []).length;
            t.asked += (marks.match(/[1+.]/g) || []).length;
            const typed = typedUntilStable(marks);
            if (typed === null) t.missed.push(text);
            else t.stable.push(typed / text.length);
        }
    }
    console.log(`\n${CASES.length} cases`);
    for (const [endpoint, t] of Object.entries(totals)) {
        const mean = t.stable.reduce((a, b) => a + b, 0) / (t.stable.length || 1);
        console.log(`${endpoint.padEnd(10)} found after ${Math.round(100 * t.found / t.asked)} % of the keystrokes; ` +
            `found at the end in ${CASES.length - t.missed.length} cases, after typing ${Math.round(100 * mean)} % of the text on average` +
            (t.missed.length ? `; never: ${t.missed.join(', ')}` : ''));
    }
}

async function showTexts(texts) {
    for (const text of texts) {
        console.log(text);
        for (const endpoint of Object.keys(ENDPOINTS)) {
            console.log(`  ${endpoint}`);
            for (const label of await suggest(endpoint, text)) console.log(`    ${label}`);
        }
    }
}

const texts = process.argv.slice(2);
(texts.length ? showTexts(texts) : compareCases()).catch(err => {
    console.error(err.message);
    process.exitCode = 1;
});
