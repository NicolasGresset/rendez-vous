package main

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"net/url"
	"strconv"
	"strings"
	"testing"
	"time"
)

// A fake MOTIS whose street times grow with the distance as the crow flies (1.2 m/s whatever the mode), and its
// street paths. Enough for the method's rules, not for its results.
func distanceMotis(t *testing.T) *MotisClient {
	parse := func(s, sep string) Point {
		parts := strings.Split(s, sep)
		lat, _ := strconv.ParseFloat(parts[0], 64)
		lon, _ := strconv.ParseFloat(parts[1], 64)
		return Point{lat, lon}
	}
	far := func(a, b Point) float64 { return haversine(a.Lat, a.Lon, b.Lat, b.Lon) }
	return fakeMotis(t, 6, func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/api/v1/one-to-many":
			var q struct {
				One  string   `json:"one"`
				Many []string `json:"many"`
			}
			_ = json.NewDecoder(r.Body).Decode(&q)
			var out []map[string]float64
			for _, m := range q.Many {
				out = append(out, map[string]float64{"duration": far(parse(q.One, ";"), parse(m, ";")) / 1.2})
			}
			_ = json.NewEncoder(w).Encode(out)
		case "/api/v6/plan":
			query, _ := url.ParseQuery(r.URL.RawQuery)
			fmt.Fprintf(w, `{"direct": [{"startTime": "2026-11-10T17:00:00Z", "endTime": "2026-11-10T17:10:00Z", "legs": [
				{"mode": %q, "startTime": "2026-11-10T17:00:00Z", "endTime": "2026-11-10T17:10:00Z",
				 "legGeometry": {"points": "_p~iF~ps|U", "precision": 7}}]}]}`, query.Get("directModes"))
		default:
			t.Errorf("unexpected call %s", r.URL.Path)
		}
	})
}

func question(kind PlaceType, modes ...Mode) Question {
	q := Question{MeetingTime: time.Date(2026, 11, 10, 19, 0, 0, 0, toulouse), PlaceType: kind}
	for _, p := range []Point{{43.60331, 1.43941}, {43.6005, 1.4760}, {43.59499, 1.43368}} {
		q.Participants = append(q.Participants, Participant{Lat: p.Lat, Lon: p.Lon, Modes: modes, People: 1})
	}
	return q
}

func TestZonesFollowTheMethodsRules(t *testing.T) {
	data, err := loadData(repoPlacesFile)
	if err != nil {
		t.Fatal(err)
	}
	for _, kind := range []PlaceType{"bar", "cafe", "restaurant"} {
		q := question(kind, ModeWalk, ModeTransit)
		motis, engine := distanceMotis(t), distanceEngine(t)
		result, err := propose(context.Background(), q, data, motis, engine)
		if err != nil {
			t.Fatal(err)
		}
		if len(result.Zones) != proposalCount || result.Scored != len(data.ByType[kind]) {
			t.Fatalf("%s: %d zones, %d scored", kind, len(result.Zones), result.Scored)
		}
		// Every place scored apart, to check the proposals against
		all := scoreEveryPlace(t, q, data, motis, engine)
		if best := all[0]; result.Zones[0].Places[0].Place != best.Place {
			t.Errorf("%s: proposed %d first, the best place is %d", kind, result.Zones[0].Places[0].Place, best.Place)
		}
		for z, zr := range result.Zones {
			zone := data.Zones[zr.Zone]
			if zone.Kind != kind {
				t.Fatalf("%s zone %d: kind %s", kind, z, zone.Kind)
			}
			// The zone's best places, best first
			var want []int
			for _, cand := range all {
				if data.Places[cand.Place].Zone == zr.Zone && len(want) < zoneShownPlaces {
					want = append(want, cand.Place)
				}
			}
			var got []int
			for _, p := range zr.Places {
				got = append(got, p.Place)
			}
			if fmt.Sprint(got) != fmt.Sprint(want) || len(zr.Places)+len(zr.Unscored) != len(zone.Members) {
				t.Errorf("%s zone %d: shown %v, want %v; %d others, %d members", kind, z, got, want, len(zr.Unscored), len(zone.Members))
			}
			if z > 0 && zr.Places[0].Score < result.Zones[z-1].Places[0].Score {
				t.Errorf("%s: zones not best first", kind)
			}
			for _, other := range result.Zones[:z] {
				a, b := data.Places[zr.Places[0].Place], data.Places[other.Places[0].Place]
				if other.Zone == zr.Zone || haversine(a.Lat, a.Lon, b.Lat, b.Lon) < zoneSpacingM {
					t.Errorf("%s: two proposals in one zone or closer than %d m: zones %d %d, %.0f m", kind, zoneSpacingM, zr.Zone, other.Zone, haversine(a.Lat, a.Lon, b.Lat, b.Lon))
				}
			}
			for _, p := range zr.Places {
				if !p.Reachable || p.Trips[0] == nil || p.Choices[0].Mode != ModeTransit && p.Choices[0].Mode != ModeWalk {
					t.Errorf("%s: place %d without an exact trip", kind, p.Place)
				}
			}
		}
	}
}

// scoreEveryPlace: every place of the question's type with its times, those everyone reaches, best first.
func scoreEveryPlace(t *testing.T, q Question, data *Data, motis *MotisClient, engine *EngineClient) []*Candidate {
	t.Helper()
	c := newComputation(q, data, motis, engine)
	for _, p := range q.Participants {
		c.people = append(c.people, p.People)
	}
	var all []*Candidate
	for _, p := range data.ByType[q.PlaceType] {
		all = append(all, newCandidate(p, len(q.Participants)))
	}
	if err := c.streetTimes(context.Background(), all); err != nil {
		t.Fatal(err)
	}
	if err := c.transitTimes(context.Background(), all); err != nil {
		t.Fatal(err)
	}
	var ranked []*Candidate
	for _, j := range rank(all, c.people) {
		ranked = append(ranked, all[j])
	}
	return ranked
}

func TestStationsAreZonesOfTheirOwn(t *testing.T) {
	data, err := loadData(repoPlacesFile)
	if err != nil {
		t.Fatal(err)
	}
	result, err := propose(context.Background(), question("station", ModeWalk, ModeBike), data, distanceMotis(t), distanceEngine(t))
	if err != nil {
		t.Fatal(err)
	}
	if result.Scored != len(data.ByType["station"]) || len(result.Zones) != proposalCount || result.Journeys != 0 {
		t.Fatalf("%d scored, %d zones, %d journeys (no transit participant)", result.Scored, len(result.Zones), result.Journeys)
	}
	for _, zr := range result.Zones {
		if zr.Zone != -1 || len(zr.Places) != 1 || len(zr.Unscored) != 0 || data.Places[zr.Places[0].Place].Zone != -1 {
			t.Errorf("station zone %+v", zr)
		}
		for i, choice := range zr.Places[0].Choices {
			if choice.Mode == ModeTransit || zr.Places[0].Trips[i] != nil {
				t.Errorf("participant %d travels by transit, a mode they did not choose", i)
			}
		}
	}
}

func TestDistinctProposals(t *testing.T) {
	// On a line: 0 and 100 m in zone 0, 600 m in zone 1, 900 m in zone 2, 1,200 m a station
	data := &Data{}
	for _, p := range []struct {
		metres float64
		zone   int
	}{{0, 0}, {100, 0}, {600, 1}, {900, 2}, {1200, -1}} {
		data.Places = append(data.Places, Place{Lat: 43.6, Lon: 1.44 + p.metres/80600, Zone: p.zone})
	}
	c := &computation{data: data}
	var all []*Candidate
	for p := range data.Places {
		all = append(all, newCandidate(p, 1))
	}
	for _, tc := range []struct {
		place     int
		proposals []int
		want      bool
	}{
		{1, []int{0}, false}, // the same zone
		{2, []int{0}, true},  // another zone, 600 m
		{3, []int{2}, false}, // another zone, 300 m
		{4, []int{3}, false}, // a station 300 m away
		{4, []int{0, 2}, true},
	} {
		if got := c.distinct(tc.place, all, tc.proposals); got != tc.want {
			t.Errorf("place %d after %v: %v, want %v", tc.place, tc.proposals, got, tc.want)
		}
	}
}

func TestAFailureOfMotisFailsTheComputation(t *testing.T) {
	data, err := loadData(repoPlacesFile)
	if err != nil {
		t.Fatal(err)
	}
	broken := fakeMotis(t, 6, func(w http.ResponseWriter, r *http.Request) {
		http.Error(w, "down", http.StatusServiceUnavailable)
	})
	if _, err := propose(context.Background(), question("bar", ModeBike), data, broken, distanceEngine(t)); !errors.Is(err, errMotis) {
		t.Errorf("err %v", err)
	}
}

func TestAFailureOfTheEngineFailsTheComputation(t *testing.T) {
	data, err := loadData(repoPlacesFile)
	if err != nil {
		t.Fatal(err)
	}
	broken := fakeEngine(t, func(w http.ResponseWriter, r *http.Request) {
		http.Error(w, "down", http.StatusServiceUnavailable)
	})
	if _, err := propose(context.Background(), question("bar", ModeBike), data, distanceMotis(t), broken); !errors.Is(err, errEngine) {
		t.Errorf("err %v", err)
	}
}

// A fake engine giving the same walk to every candidate to whoever has walk or transit, without bounding it (the
// middleware applies the short walk's limit itself).
func walkingEngine(t *testing.T, version string, seconds float64) *EngineClient {
	return fakeEngine(t, func(w http.ResponseWriter, r *http.Request) {
		var q engineTimesRequest
		_ = json.NewDecoder(r.Body).Decode(&q)
		var times []map[string]any
		for _, p := range q.Participants {
			entry := map[string]any{}
			if p.Walk || p.Transit {
				entry["walk"] = []float64{seconds}
			}
			times = append(times, entry)
		}
		_ = json.NewEncoder(w).Encode(map[string]any{"places": version, "times": times})
	})
}

func TestShortWalkOfATransitParticipant(t *testing.T) {
	data := &Data{Places: []Place{{ID: "node/1", Lat: 43.6, Lon: 1.44}}, ByType: map[PlaceType][]int{"bar": {0}},
		Version: DataVersion{SHA256: "abc"}}
	cases := []struct {
		name    string
		modes   []Mode
		seconds float64
		walks   bool
	}{
		{"transit only, a short walk", []Mode{ModeTransit}, 600, true},
		{"transit only, exactly 15 min", []Mode{ModeTransit}, 900, true},
		{"transit only, over 15 min", []Mode{ModeTransit}, 901, false},
		{"transit and bike, a short walk", []Mode{ModeBike, ModeTransit}, 600, true},
		{"walk and transit: no limit", []Mode{ModeWalk, ModeTransit}, 1800, true},
		{"bike only: no walk", []Mode{ModeBike}, 600, false},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			q := Question{PlaceType: "bar", Participants: []Participant{{Lat: 43.59, Lon: 1.43, Modes: tc.modes, People: 1}}}
			c := newComputation(q, data, distanceMotis(t), walkingEngine(t, "abc", tc.seconds))
			cand := newCandidate(0, 1)
			if err := c.streetTimes(context.Background(), []*Candidate{cand}); err != nil {
				t.Fatal(err)
			}
			if _, walks := cand.Times[0][ModeWalk]; walks != tc.walks {
				t.Errorf("times %v, want a walk: %v", cand.Times[0], tc.walks)
			}
		})
	}
}
