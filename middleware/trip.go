package main

// The legs of the answer's trips, as the page reads them.

import "time"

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
