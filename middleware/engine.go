package main

// The client of the home-made engine (engine/, docs/engine.md § The HTTP API): every participant's walk, transit,
// bike and car times to every candidate of a type in one call, and the transit trips shown. Its times are seconds from the meeting
// time: the time zone stays here.

import (
	"context"
	"errors"
	"fmt"
	"time"
)

const (
	engineCallTimeout = 10 * time.Second
	engineMaxAnswer   = 16 << 20
	engineMaxTrips    = 500 // trips per call, the engine's limit
	engineMaxPaths    = 500 // paths per call, the engine's limit
)

// errEngine is a failure of the engine itself (status, unreadable or inconsistent answer).
var errEngine = errors.New("engine")

// EngineClient calls the engine. Its slots bound the calls in flight for the whole middleware.
type EngineClient struct {
	jsonClient
}

func NewEngineClient(base string, parallel int) *EngineClient {
	return &EngineClient{newJSONClient(base, parallel, errEngine, engineCallTimeout, engineMaxAnswer)}
}

// engineMeetingTime is the meeting time as the engine reads it, Toulouse time.
func engineMeetingTime(t time.Time) string { return t.In(toulouse).Format("2006-01-02T15:04") }

// EngineTimes are the times of /v1/times: for each participant, by mode (walk, transit, bike, car), one duration in seconds per
// candidate of the type, in Data.ByType's order (Unreachable when none); a mode not asked is absent.
type EngineTimes []map[Mode][]float64

// Times asks every participant's walk, transit, bike and car times to every candidate of the type. The engine must hold the
// same places file (version), since its columns follow the file's order.
func (c *EngineClient) Times(ctx context.Context, q Question, version string, candidates int) (EngineTimes, error) {
	type participant struct {
		Lat     float64 `json:"lat"`
		Lon     float64 `json:"lon"`
		Walk    bool    `json:"walk"`
		Transit bool    `json:"transit"`
		Bike    bool    `json:"bike"`
		Car     bool    `json:"car"`
	}
	payload := struct {
		MeetingTime  string        `json:"meetingTime"`
		PlaceType    PlaceType     `json:"placeType"`
		Participants []participant `json:"participants"`
	}{MeetingTime: engineMeetingTime(q.MeetingTime), PlaceType: q.PlaceType}
	for _, p := range q.Participants {
		payload.Participants = append(payload.Participants, participant{Lat: p.Lat, Lon: p.Lon,
			Walk: p.has(ModeWalk), Transit: p.has(ModeTransit), Bike: p.has(ModeBike), Car: p.has(ModeCar)})
	}
	var answer struct {
		Places string `json:"places"`
		Times  []struct {
			Walk    []*float64 `json:"walk"`
			Transit []*float64 `json:"transit"`
			Bike    []*float64 `json:"bike"`
			Car     []*float64 `json:"car"`
		} `json:"times"`
	}
	if err := c.call(ctx, c.postJSON("/v1/times", payload), &answer); err != nil {
		return nil, err
	}
	if answer.Places != version {
		return nil, fmt.Errorf("%w: places file %q, the middleware's is %q", errEngine, answer.Places, version)
	}
	if len(answer.Times) != len(q.Participants) {
		return nil, fmt.Errorf("%w: times for %d participants of %d", errEngine, len(answer.Times), len(q.Participants))
	}
	times := make(EngineTimes, len(answer.Times))
	for i, t := range answer.Times {
		times[i] = map[Mode][]float64{}
		for mode, column := range map[Mode][]*float64{ModeWalk: t.Walk, ModeTransit: t.Transit, ModeBike: t.Bike, ModeCar: t.Car} {
			if column == nil {
				continue
			}
			if len(column) != candidates {
				return nil, fmt.Errorf("%w: %d %s times for %d candidates", errEngine, len(column), mode, candidates)
			}
			seconds := make([]float64, candidates)
			for j, s := range column {
				seconds[j] = Unreachable
				if s != nil {
					seconds[j] = *s
				}
			}
			times[i][mode] = seconds
		}
	}
	return times, nil
}

// TripRequest is a transit trip asked of the engine: from a participant to a candidate (its id in the places file).
type TripRequest struct {
	From Point
	To   string
}

// engineTrip is a trip as the engine writes it, times in seconds from the meeting time.
type engineTrip struct {
	Seconds   float64 `json:"seconds"`
	Wait      float64 `json:"wait"`
	Departure int     `json:"departure"`
	Arrival   int     `json:"arrival"`
	Legs      []struct {
		Mode      string    `json:"mode"`
		From      string    `json:"from"`
		To        string    `json:"to"`
		Departure int       `json:"departure"`
		Arrival   int       `json:"arrival"`
		Path      *Polyline `json:"path"`
		Line      string    `json:"line"`
		Headsign  string    `json:"headsign"`
		Color     string    `json:"color"`
		Stops     int       `json:"stops"`
	} `json:"legs"`
}

// Trips asks the transit trips for a meeting time, by calls of engineMaxTrips at most; nil where there is none.
func (c *EngineClient) Trips(ctx context.Context, meeting time.Time, requests []TripRequest) ([]*Trip, error) {
	type point struct {
		Lat float64 `json:"lat"`
		Lon float64 `json:"lon"`
	}
	type trip struct {
		From point  `json:"from"`
		To   string `json:"to"`
	}
	at := func(seconds int) time.Time { return meeting.Add(time.Duration(seconds) * time.Second) }
	trips := make([]*Trip, 0, len(requests))
	for start := 0; start < len(requests); start += engineMaxTrips {
		part := requests[start:min(start+engineMaxTrips, len(requests))]
		payload := struct {
			MeetingTime string `json:"meetingTime"`
			Trips       []trip `json:"trips"`
		}{MeetingTime: engineMeetingTime(meeting)}
		for _, r := range part {
			payload.Trips = append(payload.Trips, trip{From: point{r.From.Lat, r.From.Lon}, To: r.To})
		}
		var answer struct {
			Trips []*engineTrip `json:"trips"`
		}
		if err := c.call(ctx, c.postJSON("/v1/trips", payload), &answer); err != nil {
			return nil, err
		}
		if len(answer.Trips) != len(part) {
			return nil, fmt.Errorf("%w: %d trips for %d asked", errEngine, len(answer.Trips), len(part))
		}
		for _, t := range answer.Trips {
			if t == nil {
				trips = append(trips, nil)
				continue
			}
			converted := &Trip{Seconds: t.Seconds, Wait: t.Wait, Departure: at(t.Departure), Arrival: at(t.Arrival)}
			for _, l := range t.Legs {
				converted.Legs = append(converted.Legs, Leg{Mode: l.Mode, From: l.From, To: l.To,
					Departure: at(l.Departure), Arrival: at(l.Arrival), Path: l.Path, Line: l.Line,
					Headsign: l.Headsign, Color: l.Color, Stops: l.Stops})
			}
			trips = append(trips, converted)
		}
	}
	return trips, nil
}

// PathRequest is a trip on the streets asked of the engine: from a participant to a candidate (its id in the places
// file), on foot, by bike or by car.
type PathRequest struct {
	From Point
	To   string
	Mode Mode
}

// StreetPath is a trip on the streets as the engine gives it: its time as the engine counts it (without the car's
// parking) and the points drawn, from the participant to the place.
type StreetPath struct {
	Seconds float64   `json:"seconds"`
	Path    *Polyline `json:"path"`
}

// Paths asks the trips on the streets, by calls of engineMaxPaths at most; nil where there is none.
func (c *EngineClient) Paths(ctx context.Context, requests []PathRequest) ([]*StreetPath, error) {
	type point struct {
		Lat float64 `json:"lat"`
		Lon float64 `json:"lon"`
	}
	type path struct {
		From point  `json:"from"`
		To   string `json:"to"`
		Mode Mode   `json:"mode"`
	}
	paths := make([]*StreetPath, 0, len(requests))
	for start := 0; start < len(requests); start += engineMaxPaths {
		part := requests[start:min(start+engineMaxPaths, len(requests))]
		var payload struct {
			Paths []path `json:"paths"`
		}
		for _, r := range part {
			payload.Paths = append(payload.Paths, path{From: point{r.From.Lat, r.From.Lon}, To: r.To, Mode: r.Mode})
		}
		var answer struct {
			Paths []*StreetPath `json:"paths"`
		}
		if err := c.call(ctx, c.postJSON("/v1/paths", payload), &answer); err != nil {
			return nil, err
		}
		if len(answer.Paths) != len(part) {
			return nil, fmt.Errorf("%w: %d paths for %d asked", errEngine, len(answer.Paths), len(part))
		}
		paths = append(paths, answer.Paths...)
	}
	return paths, nil
}
