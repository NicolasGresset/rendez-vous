package main

// The method (decided by the user 2026-12-13, docs/evaluation.md § Every place scored): every place of the type
// scored with exact times (walk and transit from the home-made engine in one call, bike and car from MOTIS), then the
// 3 best places in distinct zones far enough apart proposed, each with its zone's best places. The zones no longer
// serve to estimate (until 2026-12-13 only their representatives were scored first, docs/evaluation.md § Zones): they
// keep the proposals diverse and present each one with its neighbours. Stations have no zones: each station is a zone
// of its own (decided by the user 2026-11-08).

import (
	"context"
	"math"
	"sort"
	"sync"
	"time"
)

// The method's constants, measured on Toulouse's bars, to measure again on other data.
const (
	zoneSpacingM      = 500    // between the places proposed
	zoneShownPlaces   = 5      // places of a proposed zone shown with their trips, the proposal included
	proposalCount     = 3      // zones proposed
	carParkingSeconds = 5 * 60 // added to every car trip
	// A participant with transit but without walking may still walk this long: a short walk is a valid way to go
	// (decided by the user 2026-11-08); longer, the place is out of reach for their modes.
	shortWalkMaxSeconds = 15 * 60
)

// ZoneResult is a proposed zone: its places shown, best first (the proposal first), and its other places.
type ZoneResult struct {
	Zone     int // index in Data.Zones, -1 for a station
	Places   []*Candidate
	Unscored []int // indices in Data.Places: the zone's other places, without trips in the answer
}

// Result is a computation's outcome, the zones best first, and what it cost.
type Result struct {
	Zones    []ZoneResult
	Scored   int // places scored
	Journeys int // transit trips asked
}

// computation holds what one question needs.
type computation struct {
	question  Question
	data      *Data
	motis     *MotisClient
	engine    *EngineClient
	people    []int
	slotStart time.Time // the meeting time
	// The engine's walk and transit times to every candidate of the type, asked once (engineTimes), and the column
	// of each candidate (an index in Data.Places) in them.
	times  EngineTimes
	column map[int]int
}

func newComputation(q Question, data *Data, motis *MotisClient, engine *EngineClient) *computation {
	return &computation{question: q, data: data, motis: motis, engine: engine, slotStart: q.MeetingTime}
}

// propose runs the method for a validated question.
func propose(ctx context.Context, q Question, data *Data, motis *MotisClient, engine *EngineClient) (*Result, error) {
	c := newComputation(q, data, motis, engine)
	for _, p := range q.Participants {
		c.people = append(c.people, p.People)
	}
	places := data.ByType[q.PlaceType]
	result := &Result{Scored: len(places)}
	if len(places) == 0 {
		return result, nil
	}

	// Every place scored
	all := make([]*Candidate, len(places))
	for j, p := range places {
		all[j] = newCandidate(p, len(q.Participants))
	}
	if err := c.streetTimes(ctx, all); err != nil {
		return nil, err
	}
	if err := c.transitTimes(ctx, all); err != nil {
		return nil, err
	}
	order := rank(all, c.people)

	// The proposals: the best places, each in another zone and far enough from those before. A zone is judged by its
	// best place: left out, its other places are too (a proposal is its zone's best place).
	var proposals []int // indices in all
	judged := map[int]bool{}
	for _, j := range order {
		if len(proposals) == proposalCount {
			break
		}
		if zone := data.Places[all[j].Place].Zone; zone >= 0 {
			if judged[zone] {
				continue
			}
			judged[zone] = true
		}
		if c.distinct(all[j].Place, all, proposals) {
			proposals = append(proposals, j)
		}
	}

	// Each proposal's zone: its best places shown, with their trips; the others listed
	var shown []*Candidate
	zones := make([][]*Candidate, len(proposals))
	for k, j := range proposals {
		zone := data.Places[all[j].Place].Zone
		for _, m := range order {
			if len(zones[k]) == zoneShownPlaces {
				break
			}
			if m == j || zone >= 0 && data.Places[all[m].Place].Zone == zone {
				zones[k] = append(zones[k], all[m])
			}
		}
		shown = append(shown, zones[k]...)
	}
	if err := c.exactTransit(ctx, shown); err != nil {
		return nil, err
	}
	result.Journeys = len(shown) * c.transitParticipants()

	// The order stays the times' (the engine's trips have the same times); the trips give the scores shown and the
	// legs. A place whose trip was not found leaves its zone.
	rank(shown, c.people)
	for k, j := range proposals {
		zr := ZoneResult{Zone: data.Places[all[j].Place].Zone}
		for _, cand := range zones[k] {
			if cand.Reachable {
				zr.Places = append(zr.Places, cand)
			}
		}
		if len(zr.Places) == 0 {
			continue // no one could still reach any of its places
		}
		if zr.Zone >= 0 {
			isShown := map[int]bool{}
			for _, cand := range zr.Places {
				isShown[cand.Place] = true
			}
			for _, m := range data.Zones[zr.Zone].Members {
				if !isShown[m] {
					zr.Unscored = append(zr.Unscored, m)
				}
			}
		}
		result.Zones = append(result.Zones, zr)
	}
	sort.SliceStable(result.Zones, func(a, b int) bool {
		return result.Zones[a].Places[0].Score < result.Zones[b].Places[0].Score
	})
	return result, nil
}

// distinct: the place is in none of the proposals' zones and at least zoneSpacingM from each of them.
func (c *computation) distinct(place int, all []*Candidate, proposals []int) bool {
	zone := c.data.Places[place].Zone
	for _, j := range proposals {
		other := all[j].Place
		if zone >= 0 && c.data.Places[other].Zone == zone || c.distance(place, other) < zoneSpacingM {
			return false
		}
	}
	return true
}

func (c *computation) distance(a, b int) float64 {
	pa, pb := c.data.Places[a], c.data.Places[b]
	return haversine(pa.Lat, pa.Lon, pb.Lat, pb.Lon)
}

func (c *computation) point(i int) Point {
	p := c.question.Participants[i]
	return Point{p.Lat, p.Lon}
}

func (c *computation) points(candidates []*Candidate) []Point {
	points := make([]Point, len(candidates))
	for j, cand := range candidates {
		p := c.data.Places[cand.Place]
		points[j] = Point{p.Lat, p.Lon}
	}
	return points
}

func (c *computation) hasMode(i int, mode Mode) bool {
	return c.question.Participants[i].has(mode)
}

// engineTimes asks the engine, once per computation, every participant's walk and transit times to every candidate
// of the type.
func (c *computation) engineTimes(ctx context.Context) error {
	if c.times != nil {
		return nil
	}
	candidates := c.data.ByType[c.question.PlaceType]
	times, err := c.engine.Times(ctx, c.question, c.data.Version.SHA256, len(candidates))
	if err != nil {
		return err
	}
	c.column = make(map[int]int, len(candidates))
	for k, place := range candidates {
		c.column[place] = k
	}
	c.times = times
	return nil
}

// engineTime is a participant's time by a mode (walk, transit) to a candidate, from the engine; false when none.
func (c *computation) engineTime(i int, mode Mode, place int) (float64, bool) {
	column, ok := c.column[place]
	seconds := c.times[i][mode]
	if !ok || seconds == nil || seconds[column] == Unreachable {
		return 0, false
	}
	return seconds[column], true
}

func (c *computation) transitParticipants() int {
	n := 0
	for i := range c.question.Participants {
		if c.hasMode(i, ModeTransit) {
			n++
		}
	}
	return n
}

// streetTimes: walk times from the engine (for a participant with transit but without walking, only up to
// shortWalkMaxSeconds), bike and car times from MOTIS, one call per participant and mode, rounded to the second, the
// car's with its parking time. The calls run at once, each keeping its durations apart; they are written into the
// candidates' times once all are done, from this goroutine only (a Go map must not be written by two goroutines at
// once: two modes of one participant share a map).
func (c *computation) streetTimes(ctx context.Context, candidates []*Candidate) error {
	if err := c.engineTimes(ctx); err != nil {
		return err
	}
	for i := range c.question.Participants {
		shortOnly := !c.hasMode(i, ModeWalk)
		if shortOnly && !c.hasMode(i, ModeTransit) {
			continue
		}
		for _, cand := range candidates {
			d, ok := c.engineTime(i, ModeWalk, cand.Place)
			if ok && !(shortOnly && d > shortWalkMaxSeconds) {
				cand.Times[i][ModeWalk] = math.Round(d)
			}
		}
	}

	points := c.points(candidates)
	type call struct {
		participant int
		mode        Mode
		durations   []float64
	}
	var calls []*call
	for i := range c.question.Participants {
		for _, mode := range []Mode{ModeBike, ModeCar} {
			if c.hasMode(i, mode) {
				calls = append(calls, &call{participant: i, mode: mode})
			}
		}
	}
	tasks := make([]func(context.Context) error, len(calls))
	for k, cl := range calls {
		cl := cl
		tasks[k] = func(ctx context.Context) (err error) {
			cl.durations, err = c.motis.StreetDurations(ctx, cl.mode, c.point(cl.participant), points)
			return err
		}
	}
	if err := runAll(ctx, tasks); err != nil {
		return err
	}
	for _, cl := range calls {
		for j, d := range cl.durations {
			if d == Unreachable {
				continue
			}
			if cl.mode == ModeCar {
				d += carParkingSeconds
			}
			candidates[j].Times[cl.participant][cl.mode] = math.Round(d)
		}
	}
	return nil
}

// transitTimes: every transit participant's time to every candidate, from the engine (exact: the trip exactTransit
// asks then has the same time).
func (c *computation) transitTimes(ctx context.Context, candidates []*Candidate) error {
	if err := c.engineTimes(ctx); err != nil {
		return err
	}
	for i := range c.question.Participants {
		for _, cand := range candidates {
			if d, ok := c.engineTime(i, ModeTransit, cand.Place); ok {
				cand.Times[i][ModeTransit] = d
			}
		}
	}
	return nil
}

// exactTransit: the transit trip of every transit participant to every candidate, in one call to the engine (by
// parts of engineMaxTrips); no trip removes the transit time.
func (c *computation) exactTransit(ctx context.Context, candidates []*Candidate) error {
	type pair struct {
		participant int
		cand        *Candidate
	}
	var pairs []pair
	var requests []TripRequest
	for i := range c.question.Participants {
		if !c.hasMode(i, ModeTransit) {
			continue
		}
		for _, cand := range candidates {
			pairs = append(pairs, pair{i, cand})
			requests = append(requests, TripRequest{From: c.point(i), To: c.data.Places[cand.Place].ID})
		}
	}
	if len(requests) == 0 {
		return nil
	}
	trips, err := c.engine.Trips(ctx, c.slotStart, requests)
	if err != nil {
		return err
	}
	for k, p := range pairs {
		i, cand, trip := p.participant, p.cand, trips[k]
		if trip == nil {
			delete(cand.Times[i], ModeTransit)
			cand.Waits[i], cand.Trips[i] = 0, nil
			continue
		}
		cand.Times[i][ModeTransit] = trip.Seconds
		cand.Waits[i], cand.Trips[i] = trip.Wait, trip
	}
	return nil
}

// runAll runs the tasks at once (the MOTIS client bounds the calls in flight) and returns the first error; the
// first failure cancels the others.
func runAll(ctx context.Context, tasks []func(context.Context) error) error {
	ctx, cancel := context.WithCancel(ctx)
	defer cancel()
	var wg sync.WaitGroup
	var once sync.Once
	var first error
	for _, task := range tasks {
		wg.Add(1)
		go func(task func(context.Context) error) {
			defer wg.Done()
			if err := task(ctx); err != nil {
				once.Do(func() { first = err; cancel() })
			}
		}(task)
	}
	wg.Wait()
	return first
}
