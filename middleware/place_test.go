package main

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"
)

// placeBody is validBody (bars) with a place id.
func placeBody(id string) string {
	soon := time.Now().In(toulouse).Add(time.Hour).Truncate(15 * time.Minute)
	body := strings.Replace(validBody, "2026-11-09T19:00", soon.Format(timeLayout), 1)
	return strings.Replace(body, `"placeType": "bar",`, `"placeType": "bar", "place": `+id+`,`, 1)
}

func postPlace(handler http.Handler, body, client string) *http.Response {
	req := httptest.NewRequest(http.MethodPost, "/v1/place", strings.NewReader(body))
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("X-Forwarded-For", client)
	rec := httptest.NewRecorder()
	handler.ServeHTTP(rec, req)
	return rec.Result()
}

func TestThePlaceRoute(t *testing.T) {
	handler, _ := proposalsHandler(t)
	res := postPlace(handler, placeBody(`"node/1"`), "203.0.113.7")
	if res.StatusCode != http.StatusOK {
		t.Fatalf("status %d: %s", res.StatusCode, body(t, res))
	}
	var answer PlaceAnswer
	if err := json.NewDecoder(res.Body).Decode(&answer); err != nil {
		t.Fatal(err)
	}
	p := answer.Place
	if p.ID != "node/1" || !p.Reachable || p.Score == nil || len(p.Trips) != 2 || p.Address.Street == "" ||
		answer.Data.SHA256 == "" || p.Trips[0].Departure == nil {
		t.Fatalf("answer %+v", answer)
	}
}

// The middleware bounds the id; the engine refuses a place that is not of a zone of the type asked: a 400, not
// counted in the client's quota.
func TestOnlyAPlaceTheEngineTakes(t *testing.T) {
	handler, _ := proposalsHandler(t)
	for name, id := range map[string]string{
		"missing": "", "empty": `""`, "too long": `"` + strings.Repeat("9", maxPlaceIDLength+1) + `"`, "a number": `42`,
		"refused by the engine": `"node/0"`,
	} {
		question := placeBody(id)
		if id == "" {
			question = strings.Replace(question, `"place": ,`, ``, 1)
		}
		res := postPlace(handler, question, "203.0.113.7")
		got := body(t, res)
		if res.StatusCode != http.StatusBadRequest || (got != `{"error":"invalid_place"}` && got != `{"error":"invalid_json"}`) {
			t.Errorf("%s: status %d, %q", name, res.StatusCode, got)
		}
	}
	for k := 0; k < placesPerMinute; k++ {
		if res := postPlace(handler, placeBody(`"node/1"`), "203.0.113.7"); res.StatusCode != http.StatusOK {
			t.Fatalf("place %d after refusals: status %d (refusals counted)", k+1, res.StatusCode)
		}
	}
}

func TestAPlaceSomeoneCannotReach(t *testing.T) {
	handler, _ := proposalsHandler(t)
	res := postPlace(handler, placeBody(`"node/far"`), "203.0.113.7")
	var answer PlaceAnswer
	if err := json.NewDecoder(res.Body).Decode(&answer); err != nil || res.StatusCode != http.StatusOK {
		t.Fatalf("status %d, %v", res.StatusCode, err)
	}
	if answer.Place.Reachable || answer.Place.Score != nil || answer.Place.Trips[0] == nil || answer.Place.Trips[1] != nil {
		t.Errorf("place %+v", answer.Place)
	}
}

func TestPlacesHaveTheirOwnQuota(t *testing.T) {
	handler, _ := proposalsHandler(t)
	for k := 0; k < perMinute; k++ {
		if res := postFrom(handler, "203.0.113.7"); res.StatusCode != http.StatusOK {
			t.Fatalf("computation %d: status %d", k+1, res.StatusCode)
		}
	}
	for k := 0; k < placesPerMinute; k++ {
		if res := postPlace(handler, placeBody(`"node/1"`), "203.0.113.7"); res.StatusCode != http.StatusOK {
			t.Fatalf("place %d after %d computations: status %d", k+1, perMinute, res.StatusCode)
		}
	}
	if res := postPlace(handler, placeBody(`"node/1"`), "203.0.113.7"); res.StatusCode != http.StatusTooManyRequests {
		t.Errorf("place %d in the minute: status %d", placesPerMinute+1, res.StatusCode)
	}
}
