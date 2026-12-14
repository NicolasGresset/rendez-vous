package main

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"sync/atomic"
	"testing"
	"time"
)

// fakeEngine answers every call with handle; the client points at it, without retry delay.
func fakeEngine(t *testing.T, handle http.HandlerFunc) *EngineClient {
	t.Helper()
	server := httptest.NewServer(handle)
	t.Cleanup(server.Close)
	client := NewEngineClient(server.URL, maxComputations)
	client.retryDelay = 0
	return client
}

// engineTimesRequest and engineTripsRequest are the bodies the engine reads.
type engineTimesRequest struct {
	MeetingTime  string    `json:"meetingTime"`
	PlaceType    PlaceType `json:"placeType"`
	Participants []struct {
		Lat, Lon                 float64
		Walk, Transit, Bike, Car bool
	} `json:"participants"`
}

type enginePathsRequest struct {
	Paths []struct {
		From struct{ Lat, Lon float64 } `json:"from"`
		To   string                     `json:"to"`
		Mode Mode                       `json:"mode"`
	} `json:"paths"`
}

type engineTripsRequest struct {
	MeetingTime string `json:"meetingTime"`
	Trips       []struct {
		From struct{ Lat, Lon float64 } `json:"from"`
		To   string                     `json:"to"`
	} `json:"trips"`
}

// A fake engine on the repository's places file whose times grow with the distance as the crow flies: walking at
// 1.2 m/s (90 min at most, 15 min for transit only), transit at 5 m/s plus 5 min, the trip arriving at the meeting
// time, cycling at 4.2 m/s (90 min at most), driving at 8 m/s (60 min at most); every street path 10 min. Enough for
// the method's rules, not for its results.
func distanceEngine(t *testing.T) *EngineClient {
	data, err := loadData(repoPlacesFile)
	if err != nil {
		t.Fatal(err)
	}
	return distanceEngineOn(t, data, 1.2)
}

func distanceEngineOn(t *testing.T, data *Data, walkSpeed float64) *EngineClient {
	return fakeEngine(t, distanceEngineHandler(t, data, walkSpeed))
}

func distanceEngineHandler(t *testing.T, data *Data, walkSpeed float64) http.HandlerFunc {
	byID := map[string]Place{}
	for _, p := range data.Places {
		byID[p.ID] = p
	}
	transit := func(meters float64) float64 { return meters/5 + 300 }
	return func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/v1/times":
			var q engineTimesRequest
			_ = json.NewDecoder(r.Body).Decode(&q)
			var times []map[string]any
			for _, p := range q.Participants {
				var walks, rides, cycles, drives []*float64
				for _, k := range data.ByType[q.PlaceType] {
					place := data.Places[k]
					meters := haversine(p.Lat, p.Lon, place.Lat, place.Lon)
					walk, ride := meters/walkSpeed, transit(meters)
					if (p.Walk && walk <= 5400) || (!p.Walk && walk <= 900) {
						walks = append(walks, &walk)
					} else {
						walks = append(walks, nil)
					}
					rides = append(rides, &ride)
					cycle := meters / 4.2 // MOTIS's speed, 90 min at most
					if cycle <= 5400 {
						cycles = append(cycles, &cycle)
					} else {
						cycles = append(cycles, nil)
					}
					drive := meters / 8
					if drive <= 3600 {
						drives = append(drives, &drive)
					} else {
						drives = append(drives, nil)
					}
				}
				entry := map[string]any{"walk": nil, "transit": nil, "bike": nil, "car": nil}
				if p.Bike {
					entry["bike"] = cycles
				}
				if p.Car {
					entry["car"] = drives
				}
				if p.Walk || p.Transit {
					entry["walk"] = walks
				}
				if p.Transit {
					entry["transit"] = rides
				}
				times = append(times, entry)
			}
			_ = json.NewEncoder(w).Encode(map[string]any{"places": data.Version.SHA256, "gtfs": "test", "times": times})
		case "/v1/trips":
			var q engineTripsRequest
			_ = json.NewDecoder(r.Body).Decode(&q)
			var trips []map[string]any
			for _, tr := range q.Trips {
				place := byID[tr.To]
				seconds := int(transit(haversine(tr.From.Lat, tr.From.Lon, place.Lat, place.Lon)))
				trips = append(trips, map[string]any{"seconds": seconds, "wait": 0, "departure": -seconds, "arrival": 0,
					"legs": []map[string]any{{"mode": "BUS", "departure": -seconds, "arrival": 0, "line": "L1",
						"path": map[string]any{"points": "_p~iF~ps|U", "precision": 5}}}})
			}
			_ = json.NewEncoder(w).Encode(map[string]any{"gtfs": "test", "trips": trips})
		case "/v1/paths":
			var q enginePathsRequest
			_ = json.NewDecoder(r.Body).Decode(&q)
			var paths []map[string]any
			for range q.Paths {
				paths = append(paths, map[string]any{"seconds": 600,
					"path": map[string]any{"points": "_p~iF~ps|U_ulLnnqC", "precision": 5}})
			}
			_ = json.NewEncoder(w).Encode(map[string]any{"paths": paths})
		default:
			t.Errorf("unexpected call %s", r.URL.Path)
		}
	}
}

func engineQuestion() Question {
	return Question{MeetingTime: time.Date(2026, 12, 15, 19, 0, 0, 0, toulouse), PlaceType: "bar",
		Participants: []Participant{
			{Lat: 43.6045, Lon: 1.4442, Modes: []Mode{ModeWalk, ModeTransit}, People: 1},
			{Lat: 43.5557, Lon: 1.4746, Modes: []Mode{ModeBike}, People: 2},
		}}
}

func TestEngineTimesAsksAndReads(t *testing.T) {
	var got engineTimesRequest
	client := fakeEngine(t, func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodPost || r.URL.Path != "/v1/times" {
			t.Errorf("%s %s", r.Method, r.URL.Path)
		}
		_ = json.NewDecoder(r.Body).Decode(&got)
		io.WriteString(w, `{"places": "abc", "gtfs": "x", "times": [
			{"walk": [600, null], "transit": [480, 1200]}, {"walk": null, "transit": null, "car": [900, null]}]}`)
	})
	q := engineQuestion()
	q.Participants[1].Modes = []Mode{ModeCar}
	times, err := client.Times(context.Background(), q, "abc", 2)
	if err != nil {
		t.Fatal(err)
	}
	if got.MeetingTime != "2026-12-15T19:00" || got.PlaceType != "bar" || !got.Participants[0].Walk ||
		!got.Participants[0].Transit || got.Participants[0].Car || got.Participants[1].Walk || got.Participants[1].Transit ||
		got.Participants[1].Bike || !got.Participants[1].Car {
		t.Errorf("request %+v", got)
	}
	walk, transit := times[0][ModeWalk], times[0][ModeTransit]
	if walk[0] != 600 || walk[1] != Unreachable || transit[0] != 480 || transit[1] != 1200 {
		t.Errorf("times %v", times[0])
	}
	if car := times[1][ModeCar]; len(times[1]) != 1 || car[0] != 900 || car[1] != Unreachable {
		t.Errorf("the car's times alone: %v", times[1])
	}
}

func TestEngineTimesOfAnotherPlacesFileAreRefused(t *testing.T) {
	client := fakeEngine(t, func(w http.ResponseWriter, r *http.Request) {
		io.WriteString(w, `{"places": "other", "times": [{"walk": [600]}, {}]}`)
	})
	if _, err := client.Times(context.Background(), engineQuestion(), "abc", 1); !errors.Is(err, errEngine) {
		t.Errorf("err %v", err)
	}
	var calls atomic.Int32
	columns := fakeEngine(t, func(w http.ResponseWriter, r *http.Request) {
		calls.Add(1)
		io.WriteString(w, `{"places": "abc", "times": [{"walk": [600, 700]}, {}]}`)
	})
	if _, err := columns.Times(context.Background(), engineQuestion(), "abc", 1); !errors.Is(err, errEngine) {
		t.Errorf("two columns for one candidate: err %v", err)
	}
	if calls.Load() != 1 { // not tried again: the same question would get the same answer
		t.Errorf("%d calls", calls.Load())
	}
}

func TestEngineTripsAreTimedFromTheMeeting(t *testing.T) {
	var got engineTripsRequest
	client := fakeEngine(t, func(w http.ResponseWriter, r *http.Request) {
		_ = json.NewDecoder(r.Body).Decode(&got)
		io.WriteString(w, `{"gtfs": "x", "trips": [null, {"seconds": 1500, "wait": 120, "departure": -1500, "arrival": -120,
			"legs": [{"mode": "SUBWAY", "from": "Capitole", "to": "Esquirol", "departure": -1200, "arrival": -120,
			          "path": {"points": "_p~iF~ps|U", "precision": 5}, "line": "A", "color": "#DB001B", "stops": 3}]}]}`)
	})
	meeting := time.Date(2026, 12, 15, 19, 0, 0, 0, toulouse)
	trips, err := client.Trips(context.Background(), meeting, []TripRequest{
		{From: Point{43.6, 1.44}, To: "node/1"}, {From: Point{43.6, 1.44}, To: "node/2"}})
	if err != nil {
		t.Fatal(err)
	}
	if got.MeetingTime != "2026-12-15T19:00" || len(got.Trips) != 2 || got.Trips[1].To != "node/2" || got.Trips[0].From.Lat != 43.6 {
		t.Errorf("request %+v", got)
	}
	if trips[0] != nil {
		t.Errorf("no trip: %+v", trips[0])
	}
	trip := trips[1]
	if trip.Seconds != 1500 || trip.Wait != 120 || !trip.Departure.Equal(meeting.Add(-25*time.Minute)) ||
		!trip.Arrival.Equal(meeting.Add(-2*time.Minute)) {
		t.Errorf("trip %+v", trip)
	}
	leg := trip.Legs[0]
	if leg.Mode != "SUBWAY" || leg.Line != "A" || leg.Stops != 3 || leg.Path.Precision != 5 ||
		!leg.Departure.Equal(meeting.Add(-20*time.Minute)) {
		t.Errorf("leg %+v", leg)
	}
}

func TestEngineTripsBySeveralCalls(t *testing.T) {
	var calls atomic.Int32
	client := fakeEngine(t, func(w http.ResponseWriter, r *http.Request) {
		calls.Add(1)
		var q engineTripsRequest
		_ = json.NewDecoder(r.Body).Decode(&q)
		if len(q.Trips) > engineMaxTrips {
			t.Errorf("%d trips in one call", len(q.Trips))
		}
		nulls := make([]any, len(q.Trips))
		_ = json.NewEncoder(w).Encode(map[string]any{"trips": nulls})
	})
	requests := make([]TripRequest, engineMaxTrips+1)
	for k := range requests {
		requests[k] = TripRequest{From: Point{43.6, 1.44}, To: fmt.Sprintf("node/%d", k)}
	}
	trips, err := client.Trips(context.Background(), time.Now(), requests)
	if err != nil || len(trips) != len(requests) || calls.Load() != 2 {
		t.Errorf("%d trips, %d calls, err %v", len(trips), calls.Load(), err)
	}
}

func TestEnginePathsAsksAndReads(t *testing.T) {
	var got enginePathsRequest
	client := fakeEngine(t, func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodPost || r.URL.Path != "/v1/paths" {
			t.Errorf("%s %s", r.Method, r.URL.Path)
		}
		_ = json.NewDecoder(r.Body).Decode(&got)
		io.WriteString(w, `{"paths": [{"seconds": 754, "path": {"points": "_p~iF~ps|U", "precision": 5}}, null]}`)
	})
	paths, err := client.Paths(context.Background(), []PathRequest{
		{From: Point{43.6045, 1.4442}, To: "node/1", Mode: ModeCar},
		{From: Point{43.5557, 1.4746}, To: "node/2", Mode: ModeBike},
	})
	if err != nil {
		t.Fatal(err)
	}
	if len(got.Paths) != 2 || got.Paths[0].To != "node/1" || got.Paths[0].Mode != ModeCar || got.Paths[1].Mode != ModeBike ||
		got.Paths[1].From.Lat != 43.5557 {
		t.Errorf("request %+v", got)
	}
	if paths[0].Seconds != 754 || paths[0].Path.Points != "_p~iF~ps|U" || paths[0].Path.Precision != 5 || paths[1] != nil {
		t.Errorf("paths %+v", paths)
	}

	var calls atomic.Int32
	short := fakeEngine(t, func(w http.ResponseWriter, r *http.Request) {
		calls.Add(1)
		io.WriteString(w, `{"paths": []}`)
	})
	if _, err := short.Paths(context.Background(), onePath); !errors.Is(err, errEngine) || calls.Load() != 1 {
		t.Errorf("no path for one asked: err %v, %d calls", err, calls.Load())
	}
}
