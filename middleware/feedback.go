package main

// POST /v1/feedback (docs/architecture.md § Feedback): a visitor's rating and comment, and, only when they tick the box,
// the page's state (positions, place type, meeting time, the answers shown) so that the author can replay it. One JSON
// file per feedback in FEEDBACK_DIR, deleted after 6 months; nothing of it in the logs.

import (
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"log/slog"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"
	"unicode/utf8"
)

const (
	// A whole answer may come back: 8 to 213 KB raw measured for the proposals (2026-11-08), plus the places asked
	maxFeedbackBytes   = 512 << 10
	maxCommentRunes    = 2000
	feedbackPerHour    = 10 // per client
	feedbackPerDay     = 20
	maxFeedbackFiles   = 2000      // beyond either bound the feedback is refused, so that nobody can fill the disk
	maxFeedbackStorage = 200 << 20 // bytes
	feedbackRetention  = 183 * 24 * time.Hour
	feedbackPurgeEvery = 24 * time.Hour
	// People per participant: the page sets no bound, the computation refuses more than 15; a feedback about it is welcome
	maxFeedbackPeople = 1000
	// Places asked one by one (POST /v1/place) in the page for the shown result
	maxFeedbackPlaces = 50
	// The file names: the time received (UTC), then random hex; sorted by name, they are sorted by time
	feedbackTimeLayout = "20060102T150405Z"
	feedbackTmpPrefix  = ".tmp-"
)

// wholeEarth is where a participant of a feedback may be. (A NaN, in no box, cannot come from JSON anyway.)
var wholeEarth = Area{MinLat: -90, MaxLat: 90, MinLon: -180, MaxLon: 180}

// feedbackRequest is the body as sent; state only with the visitor's consent.
type feedbackRequest struct {
	Rating  *int                `json:"rating"`
	Comment *string             `json:"comment"`
	Phone   *bool               `json:"phone"`
	State   *feedbackStateInput `json:"state"`
}

type feedbackStateInput struct {
	City         *string            `json:"city"`
	MeetingTime  *string            `json:"meetingTime"`
	PlaceType    *string            `json:"placeType"`
	Participants []participantInput `json:"participants"`
	Answer       *Answer            `json:"answer"`
	Places       []PlaceAnswer      `json:"places"`
	Selected     *int               `json:"selected"`
}

// Feedback is what is stored: validated values only.
type Feedback struct {
	Received time.Time      `json:"received"`
	Rating   *int           `json:"rating,omitempty"`
	Comment  string         `json:"comment"`
	Phone    bool           `json:"phone"`
	State    *FeedbackState `json:"state,omitempty"`
}

// FeedbackState is the page as the visitor saw it: the participants placed (all of them, even fewer than two), and the
// answers shown, as received from this service.
type FeedbackState struct {
	City         string                `json:"city,omitempty"`
	MeetingTime  string                `json:"meetingTime,omitempty"`
	PlaceType    PlaceType             `json:"placeType,omitempty"`
	Participants []FeedbackParticipant `json:"participants"`
	Answer       *Answer               `json:"answer,omitempty"`
	Places       []PlaceAnswer         `json:"places,omitempty"`
	Selected     *int                  `json:"selected,omitempty"` // index among the answer's places, then its zones' others
}

type FeedbackParticipant struct {
	Lat    float64 `json:"lat"`
	Lon    float64 `json:"lon"`
	Modes  []Mode  `json:"modes"`
	People int     `json:"people"`
}

// readFeedback decodes and validates the body of POST /v1/feedback.
func readFeedback(w http.ResponseWriter, r *http.Request) (Feedback, *requestError) {
	var req feedbackRequest
	if refusal := decodeBodyLimited(w, r, &req, maxFeedbackBytes); refusal != nil {
		return Feedback{}, refusal
	}
	return validateFeedback(req)
}

func validateFeedback(req feedbackRequest) (Feedback, *requestError) {
	var f Feedback
	if req.Rating != nil {
		if *req.Rating < 1 || *req.Rating > 5 {
			return f, refuse("invalid_rating")
		}
		f.Rating = req.Rating
	}
	if req.Comment != nil {
		f.Comment = strings.TrimSpace(*req.Comment)
		if !utf8.ValidString(f.Comment) || utf8.RuneCountInString(f.Comment) > maxCommentRunes {
			return f, refuse("invalid_comment")
		}
	}
	if f.Rating == nil && f.Comment == "" {
		return f, refuse("empty_feedback")
	}
	if req.Phone == nil {
		return f, refuse("invalid_json")
	}
	f.Phone = *req.Phone
	if req.State != nil {
		state, refusal := validateFeedbackState(*req.State)
		if refusal != nil {
			return f, refusal
		}
		f.State = state
	}
	return f, nil
}

// validateFeedbackState checks the page's state like a question, but leniently: any number of participants up to the
// maximum, maybe without modes, anywhere (being told out of the area is worth a feedback), a meeting time maybe past (the
// feedback may come later). Nothing here asks the engine: its failure is worth a feedback too.
func validateFeedbackState(in feedbackStateInput) (*FeedbackState, *requestError) {
	s := &FeedbackState{Participants: []FeedbackParticipant{}}
	if in.City != nil {
		s.City = *in.City // one of the cities served: handleFeedback checks it
	}
	if in.MeetingTime != nil {
		meeting, err := time.Parse(timeLayout, *in.MeetingTime)
		if err != nil || meeting.Format(timeLayout) != *in.MeetingTime {
			return nil, refuse("invalid_time")
		}
		s.MeetingTime = *in.MeetingTime
	}
	if in.PlaceType != nil {
		if !validPlaceTypes[PlaceType(*in.PlaceType)] {
			return nil, refuse("invalid_place_type")
		}
		s.PlaceType = PlaceType(*in.PlaceType)
	}
	if len(in.Participants) > maxParticipants {
		return nil, refuse("invalid_participants")
	}
	for i, p := range in.Participants {
		if p.Lat == nil || p.Lon == nil || !wholeEarth.contains(*p.Lat, *p.Lon) {
			return nil, refuseParticipant("invalid_position", i)
		}
		if len(p.Modes) > len(validModes) {
			return nil, refuseParticipant("invalid_modes", i)
		}
		modes := make([]Mode, 0, len(p.Modes))
		seen := map[Mode]bool{}
		for _, m := range p.Modes {
			mode := Mode(m)
			if !validModes[mode] || seen[mode] {
				return nil, refuseParticipant("invalid_modes", i)
			}
			seen[mode] = true
			modes = append(modes, mode)
		}
		if p.People == nil || *p.People < 1 || *p.People > maxFeedbackPeople {
			return nil, refuseParticipant("invalid_people", i)
		}
		s.Participants = append(s.Participants, FeedbackParticipant{Lat: *p.Lat, Lon: *p.Lon, Modes: modes, People: *p.People})
	}
	if len(in.Places) > maxFeedbackPlaces || (len(in.Places) > 0 && in.Answer == nil) {
		return nil, refuse("invalid_answer")
	}
	if in.Answer != nil {
		if refusal := checkFeedbackAnswer(in.Answer); refusal != nil {
			return nil, refusal
		}
		s.Answer, s.Places = in.Answer, in.Places
	}
	if in.Selected != nil {
		if in.Answer == nil || *in.Selected < 0 || *in.Selected >= candidatesOf(in.Answer) {
			return nil, refuse("invalid_selected")
		}
		s.Selected = in.Selected
	}
	return s, nil
}

// checkFeedbackAnswer checks that the indices of an answer sent back point inside it (its shape was checked by the
// strict decoding): the replay would otherwise fail on it.
func checkFeedbackAnswer(a *Answer) *requestError {
	for _, j := range a.Proposals {
		if j < 0 || j >= len(a.Places) {
			return refuse("invalid_answer")
		}
	}
	for _, z := range a.Zones {
		for _, j := range z.Places {
			if j < 0 || j >= len(a.Places) {
				return refuse("invalid_answer")
			}
		}
	}
	for _, p := range a.Places {
		if p.Zone != nil && (*p.Zone < 0 || *p.Zone >= len(a.Zones)) {
			return refuse("invalid_answer")
		}
	}
	return nil
}

// candidatesOf counts the page's candidates of an answer: its places, then its zones' other places.
func candidatesOf(a *Answer) int {
	n := len(a.Places)
	for _, z := range a.Zones {
		n += len(z.Others)
	}
	return n
}

// errFeedbackFull: the bounds of the storage are reached.
var errFeedbackFull = errors.New("feedback storage full")

// feedbackStore writes the feedback files into one directory, within bounds, and deletes them after the retention.
type feedbackStore struct {
	mu  sync.Mutex
	dir string
}

// newFeedbackStore checks that the directory can be written (a file created and removed): nil and the reason when not.
func newFeedbackStore(dir string) (*feedbackStore, error) {
	if dir == "" {
		return nil, errors.New("FEEDBACK_DIR is empty")
	}
	probe, err := os.CreateTemp(dir, feedbackTmpPrefix)
	if err != nil {
		return nil, err
	}
	probe.Close()
	if err := os.Remove(probe.Name()); err != nil {
		return nil, err
	}
	return &feedbackStore{dir: dir}, nil
}

// save writes the feedback in a file of its own (written apart, then renamed: never a half-written file), unless the
// directory already holds maxFeedbackFiles files or maxFeedbackStorage bytes.
func (s *feedbackStore) save(f Feedback) error {
	content, err := json.MarshalIndent(f, "", " ")
	if err != nil {
		return err
	}
	content = append(content, '\n')
	suffix := make([]byte, 4)
	if _, err := rand.Read(suffix); err != nil {
		return err
	}
	name := fmt.Sprintf("%s-%s.json", f.Received.UTC().Format(feedbackTimeLayout), hex.EncodeToString(suffix))

	s.mu.Lock()
	defer s.mu.Unlock()
	entries, err := os.ReadDir(s.dir)
	if err != nil {
		return err
	}
	files, size := 0, int64(len(content))
	for _, e := range entries {
		if info, err := e.Info(); err == nil && e.Type().IsRegular() {
			files++
			size += info.Size()
		}
	}
	if files >= maxFeedbackFiles || size > maxFeedbackStorage {
		return errFeedbackFull
	}
	tmp := filepath.Join(s.dir, feedbackTmpPrefix+name)
	// 0644: read by the author's account on the machine, the files being written by the container's user
	if err := os.WriteFile(tmp, content, 0o644); err != nil {
		os.Remove(tmp)
		return err
	}
	return os.Rename(tmp, filepath.Join(s.dir, name))
}

// purge deletes the feedback received more than feedbackRetention before now (by the time in their name), and the
// files left half-written by a stop; returns how many feedback files it deleted.
func (s *feedbackStore) purge(now time.Time) (int, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	entries, err := os.ReadDir(s.dir)
	if err != nil {
		return 0, err
	}
	deleted := 0
	for _, e := range entries {
		name := e.Name()
		if strings.HasPrefix(name, feedbackTmpPrefix) {
			os.Remove(filepath.Join(s.dir, name))
			continue
		}
		stamp, _, found := strings.Cut(name, "-")
		received, err := time.Parse(feedbackTimeLayout, stamp)
		if !found || err != nil || now.Sub(received) < feedbackRetention {
			continue
		}
		if err := os.Remove(filepath.Join(s.dir, name)); err == nil {
			deleted++
		}
	}
	return deleted, nil
}

// handleFeedback validates the feedback, counts it for its client, and stores it.
func (svc *service) handleFeedback(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodPost {
		writeError(w, http.StatusMethodNotAllowed, "method_not_allowed")
		return
	}
	if svc.feedback == nil {
		writeError(w, http.StatusServiceUnavailable, "feedback_unavailable")
		return
	}
	f, refusal := readFeedback(w, r)
	if refusal != nil {
		writeRequestError(w, refusal)
		return
	}
	if f.State != nil && len(svc.cities) > 0 {
		if f.State.City == "" {
			f.State.City = svc.cities[0].ID // a page opened before the cities
		} else if svc.city(f.State.City) == nil {
			writeError(w, http.StatusBadRequest, "unknown_city")
			return
		}
	}
	key := clientKey(r)
	if ok, wait := svc.feedbackLimits.allow(key, time.Now()); !ok {
		writeRetry(w, http.StatusTooManyRequests, "rate_limited", retryAfter(wait))
		return
	}
	f.Received = time.Now().UTC().Truncate(time.Second)
	if err := svc.feedback.save(f); err != nil {
		svc.feedbackLimits.undo(key)
		if errors.Is(err, errFeedbackFull) {
			svc.logger.Error("feedback storage full")
		} else {
			svc.logger.Error("feedback", "error", err.Error())
		}
		writeError(w, http.StatusServiceUnavailable, "feedback_unavailable")
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	writeJSON(w, http.StatusOK, map[string]string{"status": "ok"})
}

// purgeEvery purges at once (the server may have been stopped for long), then every period, until stop is closed.
func (s *feedbackStore) purgeEvery(period time.Duration, stop <-chan struct{}, logger *slog.Logger) {
	purge := func(now time.Time) {
		if deleted, err := s.purge(now); err != nil {
			logger.Error("feedback purge", "error", err.Error())
		} else if deleted > 0 {
			logger.Info("feedback purged", "deleted", deleted)
		}
	}
	purge(time.Now())
	ticker := time.NewTicker(period)
	defer ticker.Stop()
	for {
		select {
		case now := <-ticker.C:
			purge(now)
		case <-stop:
			return
		}
	}
}
