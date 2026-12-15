package main

// The cities served (docs/architecture.md § The middleware serves several cities): one engine each, named by ENGINES. What
// the middleware needs to know of a city (its area, its time zone, the days of its timetable) is asked to its engine,
// which reads it from the city's configuration (cities/), and asked again every minute: a new timetable changes the days.

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"net/url"
	"regexp"
	"strings"
	"sync/atomic"
	"time"
	_ "time/tzdata" // the time zone database inside the binary: a city's time does not depend on the image
)

const (
	cityRefreshPeriod = time.Minute
	cityRetryPeriod   = 5 * time.Second // after a failure: an engine starting is ready after a few seconds
	dayLayout         = "20060102"      // the timetable's days, as the engine writes them
)

// Area is a box in degrees, as the engine writes it.
type Area struct {
	MinLat float64 `json:"minLat"`
	MaxLat float64 `json:"maxLat"`
	MinLon float64 `json:"minLon"`
	MaxLon float64 `json:"maxLon"`
}

func (a Area) contains(lat, lon float64) bool {
	return lat >= a.MinLat && lat <= a.MaxLat && lon >= a.MinLon && lon <= a.MaxLon
}

// Position is a point, in degrees.
type Position struct {
	Lat float64 `json:"lat"`
	Lon float64 `json:"lon"`
}

// CityInfo is what an engine says of its city (GET /v1/city), given to the page by GET /v1/cities.
type CityInfo struct {
	ID        string   `json:"id"`
	Name      string   `json:"name"`
	Timezone  string   `json:"timezone"`
	Area      Area     `json:"area"`      // where places are looked for
	StartArea Area     `json:"startArea"` // where people may start
	Center    Position `json:"center"`    // the middle of its places, where the map opens
	Days      []string `json:"days"`      // the timetable's first and last days; null without any
	Credits   []string `json:"credits"`   // the timetables' publishers
	Places    string   `json:"places"`    // the version of its places file

	location *time.Location
}

// check refuses an answer that could not be used, and loads the time zone.
func (info *CityInfo) check() error {
	if info.ID == "" || info.Name == "" || info.Places == "" {
		return errors.New("a city without id, name or places")
	}
	if !info.StartArea.contains(info.Center.Lat, info.Center.Lon) {
		return errors.New("a city whose center is out of its area")
	}
	if len(info.Days) != 0 && len(info.Days) != 2 {
		return errors.New("a timetable without its first and last days")
	}
	for _, day := range info.Days {
		if _, err := time.Parse(dayLayout, day); err != nil {
			return errors.New("an unreadable day of the timetable")
		}
	}
	location, err := time.LoadLocation(info.Timezone)
	if err != nil || info.Timezone == "" {
		return errors.New("an unknown time zone")
	}
	info.location = location
	return nil
}

// covers tells whether the timetable has the day of t, a time of the city.
func (info *CityInfo) covers(t time.Time) bool {
	// Days written YYYYMMDD are in the same order as text and as dates
	day := t.Format(dayLayout)
	return len(info.Days) == 2 && info.Days[0] <= day && day <= info.Days[1]
}

// placesFile is a city's places file, compressed as the engine gives it.
type placesFile struct {
	version string
	gzipped []byte
}

// City is a city served. Its engine is asked in the background (watch) while the requests read what it said: each
// atomic.Pointer is replaced in one go, so that a request sees the former value or the new one, never half of each,
// without a lock. Both are nil until the engine answered once.
type City struct {
	ID        string
	engine    *EngineClient
	info      atomic.Pointer[CityInfo]
	places    atomic.Pointer[placesFile]
	available atomic.Bool // the engine answered the last time
}

// refresh asks the engine what it serves; its places file only when its version changed. After a failure, what was
// known stays.
func (c *City) refresh(ctx context.Context) error {
	err := c.ask(ctx)
	c.available.Store(err == nil)
	return err
}

func (c *City) ask(ctx context.Context) error {
	info, err := c.engine.City(ctx)
	if err != nil {
		return err
	}
	// A mistake in ENGINES would otherwise answer the questions about a city with the places of another
	if info.ID != c.ID {
		return fmt.Errorf("%w: it serves another city, %q", errEngine, info.ID)
	}
	c.info.Store(info)
	if known := c.places.Load(); known != nil && known.version == info.Places {
		return nil
	}
	places, err := c.engine.PlacesFile(ctx)
	if err != nil {
		return err
	}
	c.places.Store(places)
	return nil
}

// watch refreshes the city until ctx ends. The log says when the engine is lost and found, not every minute.
func (c *City) watch(ctx context.Context, logger *slog.Logger) {
	for first := true; ; first = false {
		before := c.available.Load()
		err := c.refresh(ctx)
		wait := cityRefreshPeriod
		switch {
		case ctx.Err() != nil:
			return
		case err != nil:
			wait = cityRetryPeriod
			if before || first {
				logger.Error("city unavailable", "city", c.ID, "error", err.Error())
			}
		case !before:
			logger.Info("city available", "city", c.ID, "days", strings.Join(c.info.Load().Days, "-"))
		}
		select {
		case <-time.After(wait):
		case <-ctx.Done():
			return
		}
	}
}

// cityID is the engine's rule for a city's id (engine/src/city.rs).
var cityID = regexp.MustCompile(`^[a-z0-9-]+$`)

// parseEngines reads ENGINES, the cities and their engines: "toulouse=http://engine:8091,lyon=http://engine-lyon:8091".
// The first city is the one of the routes without a city. parallel: the calls at once to each engine.
func parseEngines(text string, parallel int) ([]*City, error) {
	var cities []*City
	seen := map[string]bool{}
	for _, item := range strings.Split(text, ",") {
		if item = strings.TrimSpace(item); item == "" {
			continue
		}
		id, address, _ := strings.Cut(item, "=")
		if !cityID.MatchString(id) {
			return nil, fmt.Errorf("ENGINES: %q: <city>=<address>, the city in lower case letters, digits and dashes", item)
		}
		if u, err := url.Parse(address); err != nil || (u.Scheme != "http" && u.Scheme != "https") || u.Host == "" {
			return nil, fmt.Errorf("ENGINES: the address of %s: http://<host>:<port>, not %q", id, address)
		}
		if seen[id] {
			return nil, fmt.Errorf("ENGINES: %s is there twice", id)
		}
		seen[id] = true
		cities = append(cities, &City{ID: id, engine: NewEngineClient(strings.TrimSuffix(address, "/"), parallel)})
	}
	if len(cities) == 0 {
		return nil, errors.New("ENGINES is empty: <city>=<address of its engine>, separated by commas")
	}
	return cities, nil
}
