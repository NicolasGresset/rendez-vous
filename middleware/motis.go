package main

// The MOTIS client: bike and car times, and the street paths drawn (walk, bike, car) (docs/architecture.md § The MOTIS
// client); walk and transit times come from the home-made engine (engine.go).

import (
	"context"
	"errors"
	"fmt"
	"net/http"
	"net/url"
	"strconv"
	"time"
)

const (
	motisCallTimeout  = 10 * time.Second // one call of the middleware to MOTIS
	motisMaxAnswer    = 16 << 20         // an answer larger than this is refused (a /plan is ~200 KB)
	streetMaxSeconds  = 4 * 3600         // a street time beyond this is no use
	matchingDistanceM = 250              // points matched to the streets within this
)

// Unreachable marks a duration MOTIS or the engine did not find.
const Unreachable = -1.0

var streetModes = map[Mode]string{ModeWalk: "WALK", ModeBike: "BIKE", ModeCar: "CAR"}

// Point is a position.
type Point struct{ Lat, Lon float64 }

func coord(f float64) string { return strconv.FormatFloat(f, 'f', -1, 64) } // shortest form, as JavaScript prints it

// motisTime is an ISO 8601 time in UTC, with milliseconds.
func motisTime(t time.Time) string { return t.UTC().Format("2006-01-02T15:04:05.000Z") }

// MotisClient calls one MOTIS server. Its slots bound the calls in flight for the whole middleware, every
// computation together (MOTIS answers at most as many calls at once as it has threads, the others wait in its queue).
type MotisClient struct {
	jsonClient
}

func NewMotisClient(base string, parallel int) *MotisClient {
	return &MotisClient{newJSONClient(base, parallel, errMotis, motisCallTimeout, motisMaxAnswer)}
}

// errMotis is a failure of MOTIS itself (status, unreadable answer); the caller's cancellation is not one.
var errMotis = errors.New("motis")

// StreetDurations gives the bike or car durations (walk ones too, unused since the engine gives them) in seconds from one point to many (Unreachable when none),
// by one forward search, 4 h at most, points matched to the streets within 250 m.
func (c *MotisClient) StreetDurations(ctx context.Context, mode Mode, one Point, many []Point) ([]float64, error) {
	motisMode, ok := streetModes[mode]
	if !ok {
		return nil, fmt.Errorf("not a street mode: %s", mode)
	}
	payload := struct {
		One                 string   `json:"one"`
		Many                []string `json:"many"`
		Mode                string   `json:"mode"`
		Max                 int      `json:"max"`
		MaxMatchingDistance int      `json:"maxMatchingDistance"`
		ArriveBy            bool     `json:"arriveBy"`
	}{One: coord(one.Lat) + ";" + coord(one.Lon), Mode: motisMode, Max: streetMaxSeconds,
		MaxMatchingDistance: matchingDistanceM, ArriveBy: false}
	for _, p := range many {
		payload.Many = append(payload.Many, coord(p.Lat)+";"+coord(p.Lon))
	}
	var answer []struct {
		Duration *float64 `json:"duration"`
	}
	if err := c.call(ctx, c.postJSON("/api/v1/one-to-many", payload), &answer); err != nil {
		return nil, err
	}
	if len(answer) != len(many) {
		return nil, fmt.Errorf("%w: %d durations for %d points", errMotis, len(answer), len(many))
	}
	durations := make([]float64, len(many))
	for i, d := range answer {
		durations[i] = Unreachable
		if d.Duration != nil {
			durations[i] = *d.Duration
		}
	}
	return durations, nil
}

// Polyline is a path as MOTIS and the engine encode it (Google's format), passed on to the page, which decodes it.
type Polyline struct {
	Points    string `json:"points"`
	Precision int    `json:"precision"`
}

// Leg is a walk or a ride of a journey, with what the page shows and draws.
type Leg struct {
	Mode      string    `json:"mode"` // MOTIS's names, which the engine uses too: WALK, BUS, SUBWAY, TRAM…; the page names them
	From      string    `json:"from,omitempty"`
	To        string    `json:"to,omitempty"`
	Departure time.Time `json:"departure"`
	Arrival   time.Time `json:"arrival"`
	Path      *Polyline `json:"path,omitempty"`
	Line      string    `json:"line,omitempty"`
	Headsign  string    `json:"headsign,omitempty"`
	Color     string    `json:"color,omitempty"` // "#RRGGBB", or empty when the feed gives none or not one
	Stops     int       `json:"stops,omitempty"` // stops travelled, the alighting one included
}

// Trip is the transit trip chosen for a participant and a place.
type Trip struct {
	Seconds   float64   `json:"seconds"` // from leaving to the meeting time or arrival, whichever is later
	Wait      float64   `json:"wait"`    // arriving before the meeting time: the wait until it
	Departure time.Time `json:"departure"`
	Arrival   time.Time `json:"arrival"`
	Legs      []Leg     `json:"legs"`
}

type motisLeg struct {
	Mode      string    `json:"mode"`
	StartTime time.Time `json:"startTime"`
	EndTime   time.Time `json:"endTime"`
	From      *struct {
		Name string `json:"name"`
	} `json:"from"`
	To *struct {
		Name string `json:"name"`
	} `json:"to"`
	LegGeometry *struct {
		Points    string `json:"points"`
		Precision int    `json:"precision"`
	} `json:"legGeometry"`
}

type motisItinerary struct {
	StartTime time.Time  `json:"startTime"`
	EndTime   time.Time  `json:"endTime"`
	Legs      []motisLeg `json:"legs"`
}

// StreetPath asks MOTIS's /plan for a walk, bike or car path: its legs (usually one), or nil
// when MOTIS finds none.
func (c *MotisClient) StreetPath(ctx context.Context, mode Mode, from, to Point) ([]Leg, error) {
	motisMode, ok := streetModes[mode]
	if !ok {
		return nil, fmt.Errorf("not a street mode: %s", mode)
	}
	query := url.Values{
		"fromPlace":     {coord(from.Lat) + "," + coord(from.Lon)},
		"toPlace":       {coord(to.Lat) + "," + coord(to.Lon)},
		"directModes":   {motisMode},
		"transitModes":  {""},
		"maxDirectTime": {strconv.Itoa(streetMaxSeconds)},
	}
	newRequest := func(ctx context.Context) (*http.Request, error) {
		return http.NewRequestWithContext(ctx, http.MethodGet, c.base+"/api/v6/plan?"+query.Encode(), nil)
	}
	var answer struct {
		Direct []motisItinerary `json:"direct"`
	}
	if err := c.call(ctx, newRequest, &answer); err != nil {
		return nil, err
	}
	if len(answer.Direct) == 0 {
		return nil, nil
	}
	return legsOf(answer.Direct[0]), nil
}

// legsOf keeps of a street itinerary's legs what the page shows and draws.
func legsOf(it motisItinerary) []Leg {
	var legs []Leg
	for _, l := range it.Legs {
		leg := Leg{Mode: l.Mode, Departure: l.StartTime, Arrival: l.EndTime}
		if l.From != nil {
			leg.From = l.From.Name
		}
		if l.To != nil {
			leg.To = l.To.Name
		}
		if l.LegGeometry != nil && l.LegGeometry.Points != "" {
			leg.Path = &Polyline{Points: l.LegGeometry.Points, Precision: l.LegGeometry.Precision}
		}
		legs = append(legs, leg)
	}
	return legs
}
