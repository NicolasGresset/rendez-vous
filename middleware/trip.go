package main

// The trips of the answer, as the engine gives them (engine.go) and the page reads them.

import "time"

// Unreachable marks a duration the engine did not find.
const Unreachable = -1.0

// Point is a position.
type Point struct{ Lat, Lon float64 }

// Polyline is a path as the engine encodes it (Google's format), passed on to the page, which decodes it.
type Polyline struct {
	Points    string `json:"points"`
	Precision int    `json:"precision"`
}

// Leg is a walk or a ride of a journey, with what the page shows and draws.
type Leg struct {
	Mode      string    `json:"mode"` // MOTIS's names, which the engine uses: WALK, BIKE, CAR, BUS, SUBWAY, TRAM…; the page names them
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
