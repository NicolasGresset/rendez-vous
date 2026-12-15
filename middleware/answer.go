package main

// The answer of POST /v1/{city}/proposals (docs/architecture.md § API contract): complete, so that the page needs no file
// to show it, and indirect (places and zones in tables, proposals as indices). The engine computes it (engine.go);
// these types write it for the page, and read it back in a visitor's feedback (feedback.go).

import "time"

type Answer struct {
	MeetingTime string        `json:"meetingTime"` // as asked, the city's time
	Proposals   []int         `json:"proposals"`   // indices in Places: each zone's best place, best first
	Zones       []AnswerZone  `json:"zones"`
	Places      []AnswerPlace `json:"places"`
	Data        DataVersion   `json:"data"`
}

// AnswerZone is a kept zone. A station is a zone of its own and has no entry: its place has no zone.
type AnswerZone struct {
	Name   string       `json:"name"`
	Kind   PlaceType    `json:"kind"`
	Places []int        `json:"places"` // indices in Answer.Places, best first
	Others []OtherPlace `json:"others"` // the zone's places without times, scored when chosen (a later route)
}

type OtherPlace struct {
	ID       string  `json:"id"` // to ask its trips (POST /v1/{city}/place)
	Name     string  `json:"name"`
	Category string  `json:"category"`
	Lat      float64 `json:"lat"`
	Lon      float64 `json:"lon"`
}

type AnswerPlace struct {
	ID       string  `json:"id"`
	Name     string  `json:"name"`
	Category string  `json:"category"`
	Lat      float64 `json:"lat"`
	Lon      float64 `json:"lon"`
	Address
	Zone  *int         `json:"zone,omitempty"` // index in Answer.Zones; absent for a station
	Score float64      `json:"score"`          // seconds, lower is better
	Trips []AnswerTrip `json:"trips"`          // one per participant, in the question's order
}

// AnswerTrip is a participant's fastest way to a place.
type AnswerTrip struct {
	Mode      Mode       `json:"mode"`
	Seconds   float64    `json:"seconds"` // scored: with transit, the wait until the meeting time when arriving early
	Travel    float64    `json:"travel"`  // shown: door to door
	Departure *time.Time `json:"departure,omitempty"`
	Arrival   *time.Time `json:"arrival,omitempty"`
	Legs      []Leg      `json:"legs"` // with transit, the journey's; otherwise the street path; empty when the engine had none
}

// PlaceAnswer is the answer of POST /v1/{city}/place: the trips to one other place of a kept zone, chosen in the page.
type PlaceAnswer struct {
	Place PlaceTrips  `json:"place"`
	Data  DataVersion `json:"data"`
}

// PlaceTrips is a place's trips. Unlike the proposals, someone may not reach it: then Reachable is false, Score is
// absent and that participant's trip is null.
type PlaceTrips struct {
	ID       string  `json:"id"`
	Name     string  `json:"name"`
	Category string  `json:"category"`
	Lat      float64 `json:"lat"`
	Lon      float64 `json:"lon"`
	Address
	Reachable bool          `json:"reachable"`
	Score     *float64      `json:"score,omitempty"`
	Trips     []*AnswerTrip `json:"trips"`
}

// Address is a place's address, as far as it is known, for the page's links and its share button.
type Address struct {
	Street   string `json:"street,omitempty"`
	Postcode string `json:"postcode,omitempty"`
	City     string `json:"city,omitempty"`
}

// DataVersion identifies the places file the engine used, for the answers (and the feedback).
type DataVersion struct {
	Sources map[string]string `json:"sources"` // dates of the OpenStreetMap, GTFS and address extracts
	SHA256  string            `json:"sha256"`  // first 12 hex digits of the file's hash
}
