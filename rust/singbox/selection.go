// V2Path modification for sing-box 1.14.8 (GPL-3.0-or-later).
package group

import (
	"github.com/sagernet/sing-box/adapter"
	"github.com/sagernet/sing-box/log"
	"github.com/sagernet/sing-box/option"
	"github.com/sagernet/sing-box/protocol/hysteria2"
	"github.com/sagernet/sing/common/json"
)

// Only the stdin reader owns the cache. Existing streams keep their original
// outbound; the selector's atomic pointer handles new connections.
func (s *Selector) V2PathSession(router adapter.Router, logger log.ContextLogger) (func() error, func([]byte) bool) {
	scope := adapter.NewScope(s.ctx, logger)
	cache := map[string]adapter.Outbound{"primary": s.outbounds["primary"], "bridge": s.outbounds["bridge"]}
	return scope.Close, func(line []byte) bool {
		var req struct {
			Tag     string                           `json:"tag"`
			Profile *option.Hysteria2OutboundOptions `json:"profile"`
		}
		if json.UnmarshalContext(s.ctx, line, &req) != nil || req.Tag == "" {
			return false
		}
		out := cache[req.Tag]
		if out == nil {
			if req.Profile == nil {
				return false
			}
			ctx := adapter.WithContext(scope.Context(), &adapter.InboundContext{Outbound: req.Tag})
			candidate, err := hysteria2.NewOutbound(ctx, router, logger, req.Tag, *req.Profile)
			if err != nil {
				return false
			}
			if err = scope.Start(req.Tag, candidate.(adapter.Lifecycle), adapter.StartStateInitialize); err != nil {
				return false
			}
			cache[req.Tag] = candidate
			out = candidate
		}
		s.selected.Store(out)
		return true
	}
}
