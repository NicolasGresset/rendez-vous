package main

// The client of the home-made engine (engine/, docs/engine.md § The HTTP API), which runs the whole method since
// 2026-12-14 (docs/architecture.md § The method moves into the engine): the proposals of a question, and the trips to
// one other place of a proposed zone. The engine counts in seconds from the meeting time: the time zone stays here.

import (
	"context"
	"errors"
	"fmt"
	"time"
)

const (
	engineCallTimeout = 10 * time.Second
	engineMaxAnswer   = 16 << 20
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

// engineParticipant is a participant as the engine reads it: the modes as flags.
type engineParticipant struct {
	Lat     float64 `json:"lat"`
	Lon     float64 `json:"lon"`
	Walk    bool    `json:"walk"`
	Transit bool    `json:"transit"`
	Bike    bool    `json:"bike"`
	Car     bool    `json:"car"`
	People  int     `json:"people"`
}

// engineQuestion is a question as the engine reads it (the place only for /v1/place).
type engineQuestion struct {
	MeetingTime  string              `json:"meetingTime"`
	PlaceType    PlaceType           `json:"placeType"`
	Participants []engineParticipant `json:"participants"`
	Place        string              `json:"place,omitempty"`
}

func newEngineQuestion(q Question) engineQuestion {
	e := engineQuestion{MeetingTime: engineMeetingTime(q.MeetingTime), PlaceType: q.PlaceType}
	for _, p := range q.Participants {
		e.Participants = append(e.Participants, engineParticipant{Lat: p.Lat, Lon: p.Lon, Walk: p.has(ModeWalk),
			Transit: p.has(ModeTransit), Bike: p.has(ModeBike), Car: p.has(ModeCar), People: p.People})
	}
	return e
}

// engineLeg is a leg as the engine writes it, times in seconds from the meeting time.
type engineLeg struct {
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
}

// engineTrip is a participant's trip as the engine writes it: departure and arrival with transit only.
type engineTrip struct {
	Mode      Mode        `json:"mode"`
	Seconds   float64     `json:"seconds"`
	Travel    float64     `json:"travel"`
	Departure *int        `json:"departure"`
	Arrival   *int        `json:"arrival"`
	Legs      []engineLeg `json:"legs"`
}

// enginePlace is a place with its trips as the engine writes it (reachable: /v1/place only).
type enginePlace struct {
	ID       string  `json:"id"`
	Name     string  `json:"name"`
	Category string  `json:"category"`
	Lat      float64 `json:"lat"`
	Lon      float64 `json:"lon"`
	Address
	Zone      *int          `json:"zone"`
	Score     *float64      `json:"score"`
	Reachable bool          `json:"reachable"`
	Trips     []*engineTrip `json:"trips"`
}

// trip is the trip as the page reads it, times in Toulouse time.
func (t *engineTrip) trip(meeting time.Time) *AnswerTrip {
	at := func(seconds int) time.Time { return meeting.Add(time.Duration(seconds) * time.Second) }
	trip := &AnswerTrip{Mode: t.Mode, Seconds: t.Seconds, Travel: t.Travel, Legs: make([]Leg, 0, len(t.Legs))}
	if t.Departure != nil && t.Arrival != nil {
		departure, arrival := at(*t.Departure), at(*t.Arrival)
		trip.Departure, trip.Arrival = &departure, &arrival
	}
	for _, l := range t.Legs {
		trip.Legs = append(trip.Legs, Leg{Mode: l.Mode, From: l.From, To: l.To, Departure: at(l.Departure),
			Arrival: at(l.Arrival), Path: l.Path, Line: l.Line, Headsign: l.Headsign, Color: l.Color, Stops: l.Stops})
	}
	return trip
}

// Proposals asks the engine the proposals of a question.
func (c *EngineClient) Proposals(ctx context.Context, q Question) (*Answer, error) {
	var got struct {
		Proposals []int         `json:"proposals"`
		Zones     []AnswerZone  `json:"zones"`
		Places    []enginePlace `json:"places"`
		Data      DataVersion   `json:"data"`
	}
	if err := c.call(ctx, c.postJSON("/v1/proposals", newEngineQuestion(q)), &got); err != nil {
		return nil, err
	}
	inconsistent := func(what string) error { return fmt.Errorf("%w: %s", errEngine, what) }
	answer := &Answer{MeetingTime: q.MeetingTime.Format(timeLayout), Proposals: []int{}, Zones: []AnswerZone{},
		Places: []AnswerPlace{}, Data: got.Data}
	for _, p := range got.Proposals {
		if p < 0 || p >= len(got.Places) {
			return nil, inconsistent("a proposal out of the places")
		}
		answer.Proposals = append(answer.Proposals, p)
	}
	for _, z := range got.Zones {
		for _, p := range z.Places {
			if p < 0 || p >= len(got.Places) {
				return nil, inconsistent("a zone's place out of the places")
			}
		}
		if z.Places == nil {
			z.Places = []int{}
		}
		if z.Others == nil {
			z.Others = []OtherPlace{}
		}
		answer.Zones = append(answer.Zones, z)
	}
	for _, p := range got.Places {
		if p.Score == nil || len(p.Trips) != len(q.Participants) || p.Zone != nil && (*p.Zone < 0 || *p.Zone >= len(got.Zones)) {
			return nil, inconsistent("a place without score, with another count of trips or out of the zones")
		}
		place := AnswerPlace{ID: p.ID, Name: p.Name, Category: p.Category, Lat: p.Lat, Lon: p.Lon, Address: p.Address,
			Zone: p.Zone, Score: *p.Score}
		for _, t := range p.Trips {
			if t == nil {
				return nil, inconsistent("a proposed place someone cannot reach")
			}
			place.Trips = append(place.Trips, *t.trip(q.MeetingTime))
		}
		answer.Places = append(answer.Places, place)
	}
	return answer, nil
}

// Place asks the engine the trips to one place of a zone of the type asked (its id, from an answer). An id the engine
// does not take is a refusal (refusedError, "invalid_place").
func (c *EngineClient) Place(ctx context.Context, q Question, id string) (*PlaceAnswer, error) {
	question := newEngineQuestion(q)
	question.Place = id
	var got struct {
		Place enginePlace `json:"place"`
		Data  DataVersion `json:"data"`
	}
	if err := c.call(ctx, c.postJSON("/v1/place", question), &got); err != nil {
		return nil, err
	}
	p := got.Place
	if len(p.Trips) != len(q.Participants) || p.Reachable != (p.Score != nil) {
		return nil, fmt.Errorf("%w: a place with another count of trips, or a score not as reachable", errEngine)
	}
	answer := &PlaceAnswer{Place: PlaceTrips{ID: p.ID, Name: p.Name, Category: p.Category, Lat: p.Lat, Lon: p.Lon,
		Address: p.Address, Reachable: p.Reachable, Score: p.Score, Trips: make([]*AnswerTrip, len(p.Trips))}, Data: got.Data}
	for i, t := range p.Trips {
		if t != nil {
			answer.Place.Trips[i] = t.trip(q.MeetingTime)
		}
	}
	return answer, nil
}
