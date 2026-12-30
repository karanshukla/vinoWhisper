"""The transcription client reaches the server over its Unix socket, and nothing else."""

import json
import shutil
import socketserver
import tempfile
import threading
from http.server import BaseHTTPRequestHandler
from pathlib import Path

import numpy as np
import pytest
import requests

from vinowhisper import client, config, doctor
from vinowhisper.client import TranscriptionClient
from vinowhisper.version import VERSION


class _Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def address_string(self):
        return "unix"  # an AF_UNIX peer has no (host, port)

    def log_message(self, format, *args):
        pass

    def do_GET(self):
        if self.path != "/health":
            self.send_error(404)
            return
        body = json.dumps({"status": "ok", "device": "FAKE", "version": VERSION}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        received = self.rfile.read(int(self.headers["Content-Length"]))
        self.server.received.append(received)
        self.server.priorities.append(self.headers.get(client.PRIORITY_HEADER))
        self.server.vocabulary.append(self.headers.get(client.VOCABULARY_HEADER))
        self.server.stop_loops.append(self.headers.get(client.STOP_LOOPS_HEADER))
        self.server.clean.append(self.headers.get(client.CLEAN_HEADER))
        text = f"{len(received)} bytes, café".encode()
        if self.headers.get(client.LANGUAGE_HEADER) == "1":
            text += b"\0fr"
        self.send_response(200)
        self.send_header("Content-Type", "text/plain; charset=utf-8")
        self.send_header("Transfer-Encoding", "chunked")
        self.end_headers()
        # Split inside the two-byte "é", as a streamed decode can.
        for piece in (text[:-1], text[-1:]):
            self.wfile.write(b"%x\r\n%s\r\n" % (len(piece), piece))
            self.wfile.flush()
        self.wfile.write(b"0\r\n\r\n")


class _Server(socketserver.ThreadingMixIn, socketserver.UnixStreamServer):
    daemon_threads = True


@pytest.fixture
def runtime_dir(monkeypatch):
    # Not tmp_path: AF_UNIX paths are limited to 107 bytes.
    path = Path(tempfile.mkdtemp(prefix="vw-"))
    monkeypatch.setenv("XDG_RUNTIME_DIR", str(path))
    yield path
    shutil.rmtree(path)


@pytest.fixture
def server(runtime_dir):
    path = runtime_dir / config.SERVER_SOCKET_RELPATH
    path.parent.mkdir()
    instance = _Server(str(path), _Handler)
    instance.received = []
    instance.priorities = []
    instance.vocabulary = []
    instance.stop_loops = []
    instance.clean = []
    thread = threading.Thread(target=instance.serve_forever, daemon=True)
    thread.start()
    yield instance
    instance.shutdown()
    instance.server_close()


def test_health_over_the_socket(server):
    assert TranscriptionClient().wait_ready()["device"] == "FAKE"


def test_transcribe_streams_over_the_socket(server):
    samples = np.linspace(-1, 1, 1600, dtype=np.float32)
    text, first_piece_s = TranscriptionClient().transcribe(samples)
    assert text == "6400 bytes, café"
    assert first_piece_s is not None
    assert server.received == [samples.astype("<f4").tobytes()]


def test_only_a_file_piece_is_marked_background(server):
    samples = np.zeros(1600, dtype=np.float32)
    TranscriptionClient().transcribe(samples)
    TranscriptionClient().transcribe(samples, background=True)
    assert server.priorities == [None, "background"]


def test_only_a_client_made_for_dictation_asks_for_the_vocabulary(server):
    samples = np.zeros(1600, dtype=np.float32)
    TranscriptionClient().transcribe(samples)
    TranscriptionClient(vocabulary=True).transcribe(samples)
    assert server.vocabulary == [None, "1"]


def test_only_a_client_made_for_captions_asks_for_loops_to_be_cut_off(server):
    samples = np.zeros(1600, dtype=np.float32)
    TranscriptionClient(language=True).transcribe(samples)
    TranscriptionClient(stop_loops=True).transcribe(samples)
    assert server.stop_loops == [None, "1"]


def test_a_caption_client_reads_the_language_heard_off_the_end_of_the_text(server):
    samples = np.zeros(1600, dtype=np.float32)
    plain = TranscriptionClient()
    assert plain.transcribe(samples)[0] == "6400 bytes, café"
    assert plain.heard_language == ""
    asking = TranscriptionClient(language=True)
    assert asking.transcribe(samples)[0] == "6400 bytes, café"
    assert asking.heard_language == "fr"


def test_an_explicit_socket_path_wins(server, monkeypatch):
    path = Path(server.server_address)
    monkeypatch.delenv("XDG_RUNTIME_DIR")
    assert TranscriptionClient(socket_path=path).wait_ready()["status"] == "ok"


def test_doctor_checks_the_same_socket(server):
    [result] = doctor._server()
    assert result.status == doctor.OK
    assert config.server_address() in result.detail


def test_no_server_is_a_connection_error_naming_the_socket(runtime_dir):
    with pytest.raises(requests.ConnectionError, match="server.sock"):
        TranscriptionClient().wait_ready()


def test_no_runtime_dir_is_a_connection_error_not_a_tmp_fallback(monkeypatch):
    monkeypatch.delenv("XDG_RUNTIME_DIR", raising=False)
    assert config.server_socket() is None
    with pytest.raises(requests.ConnectionError, match="XDG_RUNTIME_DIR"):
        TranscriptionClient().wait_ready()


def test_a_relative_runtime_dir_counts_as_unset(monkeypatch):
    monkeypatch.setenv("XDG_RUNTIME_DIR", "run/user/1000")
    assert config.server_socket() is None


def test_nothing_but_the_socket_is_reachable(runtime_dir):
    session = client.session()
    assert list(session.adapters) == ["http://"]
    with pytest.raises(requests.exceptions.InvalidSchema):
        session.get("https://example.com/", timeout=1)


def test_proxy_settings_in_the_environment_are_ignored(monkeypatch):
    # requests would otherwise apply http_proxy, sending the audio and transcripts to the proxy.
    monkeypatch.setenv("http_proxy", "http://proxy.example:3128")
    monkeypatch.setenv("HTTP_PROXY", "http://proxy.example:3128")
    monkeypatch.delenv("no_proxy", raising=False)
    monkeypatch.delenv("NO_PROXY", raising=False)
    session = TranscriptionClient()._session
    settings = session.merge_environment_settings(
        f"{client.BASE_URL}/transcribe", {}, None, None, None
    )
    assert not settings["proxies"]


def test_a_clean_decode_is_asked_for_only_while_cleanup_is_on(server):
    """Read per request, so the switch in Settings applies to the next dictation."""
    switch = [False]
    dictation = TranscriptionClient(clean=lambda: switch[0])
    samples = np.zeros(1600, dtype=np.float32)
    dictation.transcribe(samples)
    switch[0] = True
    dictation.transcribe(samples)
    assert server.clean == [None, "1"]
