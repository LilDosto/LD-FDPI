// Modified by the BypaxDPI project: this file is not part of upstream SpoofDPI v1.5.3 (Apache-2.0).

package tun

import (
	"context"
	"errors"
	"net"
	"testing"

	"github.com/miekg/dns"
	"github.com/rs/zerolog"
	"github.com/xvzc/spoofdpi/internal/config"
)

type fakeDNS struct {
	resp *dns.Msg
	err  error
	hits int
}

func (f *fakeDNS) Exchange(_ context.Context, _ *dns.Msg) (*dns.Msg, error) {
	f.hits++
	return f.resp, f.err
}

func newQuery(name string, qtype uint16) *dns.Msg {
	q := new(dns.Msg)
	q.SetQuestion(dns.Fqdn(name), qtype)
	q.Id = 4242
	return q
}

func TestAnswerDNSRewritesID(t *testing.T) {
	upstream := new(dns.Msg)
	upstream.SetQuestion("discord.com.", dns.TypeA)
	upstream.Id = 0
	upstream.Answer = []dns.RR{&dns.A{
		Hdr: dns.RR_Header{Name: "discord.com.", Rrtype: dns.TypeA, Class: dns.ClassINET, Ttl: 60},
		A:   net.ParseIP("162.159.128.233"),
	}}
	f := &fakeDNS{resp: upstream}
	h := &UDPHandler{cfg: &config.RuntimeConfig{}, dns: f}

	resp := h.answerDNS(context.Background(), zerolog.Nop(), newQuery("discord.com", dns.TypeA))
	if resp.Id != 4242 || len(resp.Answer) != 1 {
		t.Fatalf("unexpected response: id=%d answers=%d", resp.Id, len(resp.Answer))
	}
}

func TestAnswerDNSSkipsAAAAWhenIPv4Only(t *testing.T) {
	f := &fakeDNS{}
	h := &UDPHandler{cfg: &config.RuntimeConfig{DNS: config.DNSOptions{QType: config.DNSQueryIPv4}}, dns: f}

	resp := h.answerDNS(context.Background(), zerolog.Nop(), newQuery("roblox.com", dns.TypeAAAA))
	if f.hits != 0 || resp.Rcode != dns.RcodeSuccess || len(resp.Answer) != 0 {
		t.Fatalf("AAAA should be answered empty without upstream (hits=%d rcode=%d)", f.hits, resp.Rcode)
	}
}

func TestAnswerDNSServfailOnUpstreamError(t *testing.T) {
	h := &UDPHandler{cfg: &config.RuntimeConfig{}, dns: &fakeDNS{err: errors.New("down")}}

	resp := h.answerDNS(context.Background(), zerolog.Nop(), newQuery("discord.com", dns.TypeA))
	if resp.Rcode != dns.RcodeServerFailure || resp.Id != 4242 {
		t.Fatalf("want SERVFAIL with query id, got rcode=%d id=%d", resp.Rcode, resp.Id)
	}
}
