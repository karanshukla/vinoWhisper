"""The HTTP server, with the transcriber faked out.

server.py imports flask and the transcriber, never openvino at import time, so
these run in CI. Nothing here loads a model or binds the real socket.
"""

import socket

import pytest

from vinowhisper import audio, config, devices, failures, listen, server

SAMPLES_PER_S = config.SAMPLE_RATE_HZ


class FakeTranscriber:
    def __init__(self, words=("a", "b"), raises=None):
        self.words = words
        self.raises = raises
        self.seen = None
        self.biased = None
        self.language = ""

    def transcribe_stream(self, samples, biased=False, heard=None, stop_loops=False, clean=False):
        self.stop_loops = stop_loops
        self.seen = samples
        self.biased = biased
        yield from self.words
        if heard is not None and self.language:
            heard(self.language)
        if self.raises is not None:
            raise self.raises

    def describe(self):
        return {"device": "CPU", "loaded": True}


@pytest.fixture
def fake(monkeypatch):
    transcriber = FakeTranscriber()
    monkeypatch.setattr(server, "transcriber", transcriber)
    monkeypatch.setattr(server, "_in_flight", 0)
    return transcriber


@pytest.fixture
def client(fake):
    return server.app.test_client()


def pcm(seconds: float) -> bytes:
    return b"\0" * (int(seconds * SAMPLES_PER_S) * audio.BYTES_PER_SAMPLE)


def test_a_valid_window_streams_the_words_back(client, fake):
    response = client.post("/transcribe", data=pcm(1))
    assert response.status_code == 200
    assert response.get_data(as_text=True) == "ab"
    assert fake.seen.size == SAMPLES_PER_S
    assert fake.seen.flags.writeable


def test_only_a_request_that_asks_gets_the_vocabulary(client, fake):
    """Captions and files send no header, so a vocabulary never reaches their decodes."""
    client.post("/transcribe", data=pcm(1)).get_data()
    assert fake.biased is False
    client.post("/transcribe", data=pcm(1), headers={"X-Vinowhisper-Vocabulary": "1"}).get_data()
    assert fake.biased is True


def test_the_language_heard_follows_the_text_only_when_asked(client, fake):
    fake.language = "fr"
    assert client.post("/transcribe", data=pcm(1)).get_data(as_text=True) == "ab"
    asked = client.post("/transcribe", data=pcm(1), headers={"X-Vinowhisper-Language": "1"})
    assert asked.get_data(as_text=True) == "ab\0fr"
    fake.language = ""
    quiet = client.post("/transcribe", data=pcm(1), headers={"X-Vinowhisper-Language": "1"})
    assert quiet.get_data(as_text=True) == "ab"


@pytest.mark.parametrize("body", [b"", b"\0" * 5, b"\0" * 7])
def test_an_empty_or_ragged_body_is_a_400(client, body):
    response = client.post("/transcribe", data=body)
    assert response.status_code == 400
    assert "multiple of 4" in response.get_json()["error"]


def test_audio_longer_than_the_window_is_refused(client):
    # Over MAX_WINDOW_S but under MAX_CONTENT_LENGTH: the duration check, not Flask's.
    body = pcm(config.MAX_WINDOW_S) + b"\0" * audio.BYTES_PER_SAMPLE
    assert len(body) <= server.app.config["MAX_CONTENT_LENGTH"]
    response = client.post("/transcribe", data=body)
    assert response.status_code == 400
    assert "short-form" in response.get_json()["error"]


def test_a_body_over_the_content_limit_is_a_413(client, fake):
    response = client.post("/transcribe", data=pcm(config.MAX_WINDOW_S + 1))
    assert response.status_code == 413
    assert fake.seen is None


def test_the_window_limit_is_what_the_content_limit_allows():
    exact = int(config.MAX_WINDOW_S * SAMPLES_PER_S) * audio.BYTES_PER_SAMPLE
    assert exact < server.app.config["MAX_CONTENT_LENGTH"] <= exact + 4096


def test_in_flight_returns_to_zero_after_a_stream(client):
    assert client.post("/transcribe", data=pcm(1)).status_code == 200
    assert server._in_flight == 0


def test_in_flight_returns_to_zero_when_the_stream_raises(monkeypatch, client):
    # A stuck counter keeps the idle watchdog from ever unloading the model.
    monkeypatch.setattr(server, "transcriber", FakeTranscriber(raises=RuntimeError("npu")))
    with pytest.raises(RuntimeError):
        client.post("/transcribe", data=pcm(1)).get_data()
    assert server._in_flight == 0


def test_in_flight_returns_to_zero_when_the_client_goes_away():
    stream = server._track_in_flight(iter(["a", "b", "c"]))
    assert next(stream) == "a"
    assert server._in_flight == 1
    stream.close()
    assert server._in_flight == 0


def test_health_names_the_version_and_the_device(client):
    body = client.get("/health").get_json()
    assert body["status"] == "ok"
    assert body["version"] == server.VERSION
    assert body["device"] == "CPU"


class Exited(Exception):
    pass


def run_watchdog(monkeypatch, *, idle_for, in_flight, ticks=3):
    """Run _idle_watchdog for a few sleeps; True if it called os._exit."""
    now = 1000.0
    monkeypatch.setattr(server, "_last_request_at", now - idle_for)
    monkeypatch.setattr(server, "_in_flight", in_flight)
    monkeypatch.setattr(server.time, "monotonic", lambda: now)
    sleeps = iter(range(ticks))

    def sleep(_seconds):
        if next(sleeps, None) is None:
            raise StopIteration

    def exit_(code):
        assert code == 0
        raise Exited

    monkeypatch.setattr(server.time, "sleep", sleep)
    monkeypatch.setattr(server.os, "_exit", exit_)
    try:
        server._idle_watchdog(60)
    except Exited:
        return True
    except StopIteration:
        return False
    raise AssertionError("the watchdog loop returned")


def test_the_watchdog_exits_once_idle(monkeypatch):
    assert run_watchdog(monkeypatch, idle_for=61, in_flight=0)


def test_the_watchdog_waits_while_recently_used(monkeypatch):
    assert not run_watchdog(monkeypatch, idle_for=59, in_flight=0)


def test_the_watchdog_never_exits_mid_decode(monkeypatch):
    assert not run_watchdog(monkeypatch, idle_for=3600, in_flight=1)


class FakeServer:
    served = False

    def serve_forever(self, poll_interval):
        FakeServer.served = True


class FakeThread:
    targets: list[object] = []

    def __init__(self, **kwargs):
        assert kwargs["target"] in (server._idle_watchdog, server._sleep_watcher)
        self.target = kwargs["target"]

    def start(self):
        FakeThread.targets.append(self.target)


class Loader:
    """Stands in for WhisperTranscriber in main(): no model, no NPU."""

    select_error: Exception | None = None
    load_error: Exception | None = None
    failure: failures.Failure | None = None

    def __init__(self, device, language, task):
        self.device = self.device_choice = device

    def select_device(self, tried=None):
        if self.select_error:
            raise self.select_error
        return devices.Selection(devices.Device("CPU", "CPU"), warnings=("below NPU",))

    def load(self):
        self.failure = type(self).failure
        if self.load_error:
            raise self.load_error


@pytest.fixture
def main_env(monkeypatch, tmp_path):
    monkeypatch.setattr(config, "LANGUAGE_FILE", tmp_path / "absent.json")
    sock = socket.socket(socket.AF_UNIX)
    sock.bind(str(tmp_path / "s"))
    monkeypatch.setattr(server.listen, "listening_socket", lambda: sock)
    monkeypatch.setattr(server, "make_server", lambda *a, **k: FakeServer())
    monkeypatch.setattr(server.threading, "Thread", FakeThread)
    # Both are for the process's whole life, which here is the test run's.
    monkeypatch.setattr(server, "_harden", lambda: None)
    monkeypatch.setattr(server, "transcriber", server.transcriber)
    FakeServer.served = False
    yield sock
    sock.close()


@pytest.mark.usefixtures("whisper_default")
def test_main_serves_once_the_model_loads(monkeypatch, main_env, capsys):
    monkeypatch.setitem(server.TRANSCRIBERS, config.WHISPER_MODEL, Loader)
    assert server.main(["--device", "CPU"]) == 0
    assert FakeServer.served
    err = capsys.readouterr().err
    assert "loading whisper-small on CPU" in err
    assert "WARNING: below NPU" in err


def test_main_fails_fast_when_the_socket_is_taken(monkeypatch, main_env, capsys):
    def taken():
        raise listen.SocketError("another server is running")

    monkeypatch.setattr(server.listen, "listening_socket", taken)
    monkeypatch.setitem(server.TRANSCRIBERS, config.WHISPER_MODEL, Loader)
    assert server.main([]) == 1
    assert "another server is running" in capsys.readouterr().err
    assert not FakeServer.served


@pytest.mark.usefixtures("whisper_default")
def test_main_reports_a_missing_device(monkeypatch, main_env, capsys):
    loader = type("L", (Loader,), {"select_error": devices.DeviceError("no NPU")})
    monkeypatch.setitem(server.TRANSCRIBERS, config.WHISPER_MODEL, loader)
    assert server.main(["--device", "NPU"]) == 1
    assert "no NPU" in capsys.readouterr().err
    assert not FakeServer.served


@pytest.mark.usefixtures("whisper_default")
def test_a_failed_load_names_how_to_clear_the_mark(monkeypatch, main_env, capsys):
    loader = type(
        "L",
        (Loader,),
        {
            "load_error": RuntimeError("compile failed"),
            "failure": failures.Failure("NPU", "2026-10-25", "compile failed"),
        },
    )
    monkeypatch.setitem(server.TRANSCRIBERS, config.WHISPER_MODEL, loader)
    assert server.main([]) == 1
    err = capsys.readouterr().err
    assert "compile failed" in err
    assert failures.CLEAR_HINT in err
    assert not FakeServer.served


class FakeCleaner:
    def __init__(self, answer=("Hello.", False), raises=None):
        self.answer, self.raises = answer, raises
        self.seen = None
        self.warmed = 0
        self.device = "NPU"

    def generate(self, system, user, max_new_tokens, budget_s=None):
        self.seen = (system, user, max_new_tokens, budget_s)
        if self.raises is not None:
            raise self.raises
        return self.answer

    def warm(self):
        self.warmed += 1

    def describe(self):
        return {"loaded": True, "loading": False, "device": "NPU", "error": None}

    def unload_if_idle(self, idle_s):
        return False

    def stalled_for(self):
        return None


@pytest.fixture
def cleaner(monkeypatch):
    fake = FakeCleaner()
    monkeypatch.setattr(server, "cleaner", fake)
    return fake


def test_cleanup_wraps_the_text_and_passes_the_budget(client, cleaner):
    from vinowhisper import cleanup

    response = client.post("/cleanup", json={"text": "um hello", "budget_s": 2.5})
    assert response.status_code == 200
    assert response.get_json() == {"text": "Hello.", "truncated": False, "device": "NPU"}
    system, user, max_new, budget = cleaner.seen
    assert system == cleanup.PROMPT
    assert user == "<transcript>um hello</transcript>"
    assert (max_new, budget) == (cleanup.max_tokens("um hello"), 2.5)


@pytest.mark.parametrize("body", [None, {}, {"text": ""}, {"text": 3}, ["um"]])
def test_cleanup_without_text_is_a_400(client, cleaner, body):
    assert client.post("/cleanup", json=body).status_code == 400
    assert cleaner.seen is None


@pytest.mark.parametrize(
    ("raises", "status"),
    [
        (server.llm.ModelMissing("the cleanup model isn't downloaded"), 409),
        (TimeoutError("past the time limit"), 504),
        (RuntimeError("could not load\ntrace"), 503),
    ],
)
def test_cleanup_failures_have_their_own_status(client, cleaner, raises, status):
    cleaner.raises = raises
    response = client.post("/cleanup", json={"text": "um hello"})
    assert response.status_code == status
    assert "\n" not in response.get_json()["error"]
    assert server._in_flight == 0


@pytest.mark.parametrize(
    "raises",
    [
        server.llm.ModelMissing("/secret/path/cleanup_model.json is missing"),
        TimeoutError("/secret/path timed out"),
        RuntimeError("/secret/path\nTraceback (most recent call last)"),
    ],
)
def test_cleanup_failures_keep_the_exception_out_of_the_response(client, cleaner, capsys, raises):
    cleaner.raises = raises
    response = client.post("/cleanup", json={"text": "um hello"})
    assert "/secret/path" not in response.get_json()["error"]
    assert "/secret/path" in capsys.readouterr().err


def test_warm_returns_at_once_and_health_reports_the_model(client, cleaner):
    response = client.post("/cleanup/warm")
    assert response.status_code == 202 and cleaner.warmed == 1
    assert client.get("/health").get_json()["cleanup"]["device"] == "NPU"


@pytest.mark.parametrize(
    ("budget", "expect"),
    [
        (2.5, 2.5),
        (None, config.CLEANUP_MAX_BUDGET_S),
        (600, config.CLEANUP_MAX_BUDGET_S),
        (0, config.CLEANUP_MAX_BUDGET_S),
        (-1, config.CLEANUP_MAX_BUDGET_S),
        (True, config.CLEANUP_MAX_BUDGET_S),
        ("5", config.CLEANUP_MAX_BUDGET_S),
    ],
)
def test_no_request_can_hold_the_model_past_the_servers_ceiling(client, cleaner, budget, expect):
    body = {"text": "um hello"} if budget is None else {"text": "um hello", "budget_s": budget}
    assert client.post("/cleanup", json=body).status_code == 200
    assert cleaner.seen[3] == expect


def test_summaries_only_open_saved_sessions_in_the_transcripts_folder(
    monkeypatch, client, tmp_path
):
    kicked = []
    monkeypatch.setattr(server.summariser, "kick", lambda paths: kicked.append(paths))
    monkeypatch.setattr(server.config, "TRANSCRIPT_DIR", tmp_path / "t")
    (tmp_path / "t").mkdir()
    inside = tmp_path / "t" / "2026-10-28-130558.vwsession"
    inside.write_bytes(b"")
    outside = tmp_path / "elsewhere.vwsession"
    outside.write_bytes(b"")

    assert client.post("/summaries", json={"paths": [str(inside)]}).status_code == 202
    assert kicked == [[inside.resolve()]]
    for raw in [str(outside), "../elsewhere.vwsession", "/etc/passwd", "t/../../x.vwsession"]:
        response = client.post("/summaries", json={"paths": [raw]})
        assert response.status_code == 400, raw
    assert client.post("/summaries", json={}).status_code == 202


def test_a_file_piece_waits_for_a_live_decode_and_then_runs(client, fake, monkeypatch):
    """A file's pieces (vinowhisper-transcribe) let captions and dictation finish first."""
    import threading

    monkeypatch.setattr(config, "BACKGROUND_YIELD_S", 5.0)
    monkeypatch.setattr(server, "_live_in_flight", 1)
    threading.Timer(0.2, server._mark_live, args=(-1,)).start()
    started = server.time.monotonic()
    response = client.post(
        "/transcribe", data=pcm(1), headers={"X-Vinowhisper-Priority": "background"}
    )
    assert response.get_data(as_text=True) == "ab"
    assert 0.15 <= server.time.monotonic() - started < 2.0
    assert server._live_in_flight == 0 and server._npu_in_flight == 0


def test_characterization_a_file_piece_only_waits_so_long(client, fake, monkeypatch):
    """characterization: the wait behind live work is bounded, not a strict priority.

    Captions decode back to back, so there is a live request in flight nearly all
    the time. Waiting for none would starve a file for as long as captions run;
    after BACKGROUND_YIELD_S the piece queues at the model's lock like anything else.
    """
    monkeypatch.setattr(config, "BACKGROUND_YIELD_S", 0.2)
    monkeypatch.setattr(server, "_live_in_flight", 1)
    response = client.post(
        "/transcribe", data=pcm(1), headers={"X-Vinowhisper-Priority": "background"}
    )
    assert response.get_data(as_text=True) == "ab"
    # Still counted as someone else's live request, untouched.
    assert server._live_in_flight == 1


def test_captions_and_dictation_never_wait(client, fake, monkeypatch):
    monkeypatch.setattr(config, "BACKGROUND_YIELD_S", 30.0)
    monkeypatch.setattr(server, "_live_in_flight", 1)
    started = server.time.monotonic()
    assert client.post("/transcribe", data=pcm(1)).get_data(as_text=True) == "ab"
    assert server.time.monotonic() - started < 2.0
    assert server._live_in_flight == 1


def test_health_says_when_captions_or_dictation_are_in_use(client, fake, monkeypatch):
    """What vinowhisper-transcribe reads to cut shorter pieces; a file's own pieces don't count."""
    monkeypatch.setattr(server, "cleaner", server.llm.CleanupModel())
    monkeypatch.setattr(server.cleaner, "warm", lambda: None)
    monkeypatch.setattr(server, "_last_live_at", float("-inf"))
    assert client.get("/health").get_json()["live_active"] is False
    client.post("/transcribe", data=pcm(1), headers={"X-Vinowhisper-Priority": "background"})
    assert client.get("/health").get_json()["live_active"] is False
    client.post("/transcribe", data=pcm(1)).get_data()
    assert client.get("/health").get_json()["live_active"] is True

    monkeypatch.setattr(server, "_last_live_at", server.time.monotonic() - config.LIVE_RECENT_S - 1)
    assert client.get("/health").get_json()["live_active"] is False
    # The dictation key going down counts before any audio has been sent.
    client.post("/cleanup/warm")
    assert client.get("/health").get_json()["live_active"] is True


def test_quit_answers_and_then_exits(client, monkeypatch):
    """The exit waits for the answer to be sent: launch.stop reads it to know how to wait."""
    exits = []
    monkeypatch.setattr(server.os, "_exit", exits.append)
    response = client.post("/quit")
    assert response.get_json() == {"stopping": True, "socket_activated": False}
    response.close()
    assert exits == [0]


def test_quit_says_when_a_socket_unit_still_holds_the_socket(client, monkeypatch):
    monkeypatch.setattr(server.os, "_exit", lambda code: None)
    monkeypatch.setattr(server.listen, "activated", lambda: True)
    assert client.post("/quit").get_json()["socket_activated"] is True


def test_stop_stops_the_running_server_and_starts_none(monkeypatch, capsys):
    monkeypatch.setattr(
        server.listen, "listening_socket", lambda: pytest.fail("--stop started a server")
    )
    from vinowhisper import launch

    stops = iter([True, False])
    monkeypatch.setattr(launch, "stop", lambda: next(stops))
    assert server.main(["--stop"]) == 0
    assert server.main(["--stop"]) == 1
    assert "did not stop" in capsys.readouterr().err


def test_the_device_comes_from_the_saved_file_unless_given(monkeypatch):
    assert server._parse_args([]).device == config.DEFAULT_DEVICE
    config.save_device("GPU")
    assert server._parse_args([]).device == "GPU"
    assert server._parse_args(["--device", "CPU"]).device == "CPU"


def test_audio_is_refused_past_the_longest_window_and_not_at_it():
    longest = int(server.config.MAX_WINDOW_S * server.config.SAMPLE_RATE_HZ)
    sample = b"\x00" * server.audio.BYTES_PER_SAMPLE
    assert server.audio_refusal(sample * longest) is None
    assert "exceeds" in server.audio_refusal(sample * (longest + 1))


@pytest.mark.parametrize("raw", [b"", b"\x00", b"\x00" * 5])
def test_audio_that_is_empty_or_not_whole_samples_is_refused(raw):
    assert "multiple of" in server.audio_refusal(raw)


@pytest.mark.parametrize("body", [None, [], "text", {}, {"text": 3}, {"text": "  "}])
def test_a_cleanup_request_without_text_is_no_request(body):
    assert server.cleanup_request(body) is None


def test_a_cleanup_request_keeps_its_text_and_takes_the_servers_ceiling_by_default():
    ceiling = server.config.CLEANUP_MAX_BUDGET_S
    assert server.cleanup_request({"text": " um hi "}) == (" um hi ", ceiling)


def test_a_cleanup_budget_is_capped_at_the_ceiling_and_kept_under_it():
    ceiling = server.config.CLEANUP_MAX_BUDGET_S
    assert server.cleanup_budget_s(ceiling + 1) == ceiling
    assert server.cleanup_budget_s(ceiling / 2) == ceiling / 2


@pytest.mark.parametrize("asked", [None, 0, -1, True, "3"])
def test_a_budget_that_is_not_a_positive_number_is_the_ceiling(asked):
    assert server.cleanup_budget_s(asked) == server.config.CLEANUP_MAX_BUDGET_S


def test_the_watchdog_exits_when_cleanup_model_stalls(monkeypatch, capsys):
    stalled_cleaner = FakeCleaner()
    stalled_cleaner.stalled_for = lambda: config.CLEANUP_STALL_S  # type: ignore[method-assign]
    monkeypatch.setattr(server, "cleaner", stalled_cleaner)
    cleared = []
    monkeypatch.setattr(server.summariser, "clear_progress", lambda: cleared.append(True))
    monkeypatch.setattr(server, "_in_flight", 1)
    monkeypatch.setattr(server.time, "sleep", lambda _s: None)
    codes = []

    def exit_(code):
        codes.append(code)
        raise Exited

    monkeypatch.setattr(server.os, "_exit", exit_)
    with pytest.raises(Exited):
        server._idle_watchdog(60)
    assert codes == [1]
    assert cleared == [True]
    assert "no token" in capsys.readouterr().err


def test_the_watchdog_waits_while_stall_is_under_the_limit(monkeypatch):
    slow_cleaner = FakeCleaner()
    slow_cleaner.stalled_for = lambda: config.CLEANUP_STALL_S - 1  # type: ignore[method-assign]
    monkeypatch.setattr(server, "cleaner", slow_cleaner)
    assert not run_watchdog(monkeypatch, idle_for=0, in_flight=1)


@pytest.mark.parametrize(
    ("line", "expected"),
    [
        ("/org/freedesktop/login1: org.freedesktop.login1.Manager.PrepareForSleep (true,)\n", True),
        (
            "/org/freedesktop/login1: org.freedesktop.login1.Manager.PrepareForSleep (false,)\n",
            False,
        ),
        (
            "/org/freedesktop/login1: org.freedesktop.login1.Manager.SessionNew ('1', objectpath '/x')\n",
            None,
        ),
        ("Monitoring signals on object /org/freedesktop/login1\n", None),
    ],
)
def test_parse_prepare_for_sleep_reads_logind_booleans(line, expected):
    assert server.parse_prepare_for_sleep(line) is expected


def test_the_flatpaks_sleep_monitor_on_the_host_ends_with_the_sandbox(monkeypatch):
    monkeypatch.setattr(server.sandbox, "flatpak_id", lambda: "io.github.karanshukla.vinowhisper")
    argv = server._sleep_monitor_argv()
    assert argv is not None
    assert argv[:4] == ["flatpak-spawn", "--host", "--watch-bus", "gdbus"]


def test_sleep_watcher_pauses_summaries_and_resumes_on_wake(monkeypatch):
    monkeypatch.setattr(server, "_sleeping", False)
    monkeypatch.setattr(server, "_npu_in_flight", 0)
    monkeypatch.setattr(server, "_last_npu_use_at", 0.0)
    monkeypatch.setattr(server.time, "monotonic", lambda: 1000.0)
    monkeypatch.setattr(server, "_sleep_monitor_argv", lambda: ["gdbus"])
    monkeypatch.setattr(server, "_pdeathsig_preexec", lambda: None)
    observed: list[bool] = []

    class FakeProcess:
        def __init__(self, lines):
            self.stdout = self._iter(lines)

        def _iter(self, lines):
            for line in lines:
                yield line
                observed.append(server.npu_busy())

        def terminate(self):
            pass

        def wait(self, timeout=None):
            return 0

    lines = [
        "Monitoring signals on object /org/freedesktop/login1\n",
        "/org/freedesktop/login1: org.freedesktop.login1.Manager.PrepareForSleep (true,)\n",
        "/org/freedesktop/login1: org.freedesktop.login1.Manager.PrepareForSleep (false,)\n",
    ]
    monkeypatch.setattr(server.subprocess, "Popen", lambda *a, **k: FakeProcess(lines))
    server._sleep_watcher()
    assert observed == [False, True, False]
    assert not server.npu_busy()


def test_sleep_watcher_resumes_summaries_if_monitor_exits(monkeypatch):
    monkeypatch.setattr(server, "_sleeping", False)
    monkeypatch.setattr(server, "_npu_in_flight", 0)
    monkeypatch.setattr(server, "_last_npu_use_at", 0.0)
    monkeypatch.setattr(server.time, "monotonic", lambda: 1000.0)
    monkeypatch.setattr(server, "_sleep_monitor_argv", lambda: ["gdbus"])
    monkeypatch.setattr(server, "_pdeathsig_preexec", lambda: None)

    class DyingProcess:
        stdout = iter(
            ["/org/freedesktop/login1: org.freedesktop.login1.Manager.PrepareForSleep (true,)\n"]
        )

        def terminate(self):
            pass

        def wait(self, timeout=None):
            return 1

    monkeypatch.setattr(server.subprocess, "Popen", lambda *a, **k: DyingProcess())
    server._sleep_watcher()
    assert not server.npu_busy()


def test_only_a_request_that_asks_has_its_loops_cut_off(client, fake):
    client.post("/transcribe", data=pcm(1.0))
    assert fake.stop_loops is False
    client.post("/transcribe", data=pcm(1.0), headers={"X-Vinowhisper-Stop-Loops": "1"})
    assert fake.stop_loops is True
