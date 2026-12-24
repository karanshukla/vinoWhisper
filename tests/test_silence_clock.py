"""Asking whether the sink is muted starts a process, so a long silence asks rarely,
and a microphone never does."""

import pytest

from vinowhisper import caption


@pytest.fixture
def sink(monkeypatch):
    state = {"now": 1000.0, "asked": 0, "muted": False}

    def sink_muted():
        state["asked"] += 1
        return state["muted"]

    monkeypatch.setattr(caption, "sink_muted", sink_muted)
    monkeypatch.setattr(caption.time, "monotonic", lambda: state["now"])
    return state


def _silent_for(clock, sink, seconds, step=0.5):
    for _ in range(int(seconds / step)):
        event = clock.event(0.0, no_speech=False)
        sink["now"] += step
    return event


def test_a_silence_shorter_than_the_notice_never_asks(sink):
    _silent_for(caption._SilenceClock(), sink, caption._SILENCE_NOTICE_AFTER_S)
    assert sink["asked"] == 0


def test_a_long_silence_asks_about_the_sink_every_ten_seconds(sink):
    _silent_for(caption._SilenceClock(), sink, caption._SILENCE_NOTICE_AFTER_S + 60)
    assert sink["asked"] == 6


def test_a_mute_shows_up_at_the_next_ask_and_holds_until_the_one_after(sink):
    clock = caption._SilenceClock()
    _silent_for(clock, sink, caption._SILENCE_NOTICE_AFTER_S + 1)
    sink["muted"] = True
    assert _silent_for(clock, sink, 5).sink_muted is False
    assert _silent_for(clock, sink, caption._SINK_RECHECK_S).sink_muted is True


def test_a_new_silence_does_not_reuse_the_last_ones_answer(sink):
    clock = caption._SilenceClock()
    _silent_for(clock, sink, caption._SILENCE_NOTICE_AFTER_S + 1)
    clock.reset()
    sink["muted"] = True
    assert _silent_for(clock, sink, caption._SILENCE_NOTICE_AFTER_S + 1).sink_muted is True


def _lane(source):
    return caption._Lane("", source, None, None, None)


def test_a_silent_microphone_never_asks_about_the_sink(sink):
    assert _silent_for(_lane("mic").silence, sink, 120).sink_muted is None
    assert sink["asked"] == 0


def test_silent_system_audio_does_ask(sink):
    assert _silent_for(_lane("output").silence, sink, 120).sink_muted is False
