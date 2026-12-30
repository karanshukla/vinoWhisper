import re
import unicodedata
import zlib
from difflib import SequenceMatcher

_ANCHOR_WORDS = 40

_MIN_MATCH_WORDS = 3

_MIN_ANCHOR_COVERAGE = 0.4

_MAX_CONSECUTIVE_REPEATS = 3
_MAX_REPEAT_UNIT_CHARS = 50
_REPEATED = re.compile(
    rf"(.{{1,{_MAX_REPEAT_UNIT_CHARS}}}?)\1{{{_MAX_CONSECUTIVE_REPEATS},}}", re.DOTALL
)

_MAX_REPEAT_UNIT_WORDS = 6

_RUNAWAY_REPEATS = 8
_RUNAWAY_CHARS = 60

_MAX_CONFIRMED_WORDS = 200

_REDECODE_RATIO = 0.6

_MIN_REALIGN_WORDS = 2

_STOP_DECODES = 3
_LOOKBACK_DECODES = 2

# Over this a decode is a loop, not speech (measured in docs/models.md, 2026-11-06).
_MAX_COMPRESSION_RATIO = 2.0

_COMPARE_STRIP = ".,!?;:\"'“”‘’()[]—–-…"


_CONTROL_CATEGORIES = frozenset({"Cc", "Cf"})


def strip_controls(text: str) -> str:
    # (pinned by `test_stitch.py::test_strip_controls_keeps_text_and_drops_what_a_terminal_would_act_on`)
    return "".join(
        " " if char.isspace() else char
        for char in text
        if char.isspace() or unicodedata.category(char) not in _CONTROL_CATEGORIES
    )


def _norm(word: str) -> str:
    # (pinned by `test_stitch.py::test_characterization_a_pure_punctuation_token_does_not_normalize_to_empty`)
    return word.strip(_COMPARE_STRIP).lower() or word.lower()


def compression_ratio(text: str) -> float:
    data = text.encode("utf-8")
    return len(data) / len(zlib.compress(data)) if data else 0.0


def is_loop(text: str) -> bool:
    return compression_ratio(text) > _MAX_COMPRESSION_RATIO


def _ends_repeating(text: str, unit_len: int) -> bool:
    repeats = max(_RUNAWAY_REPEATS, -(-_RUNAWAY_CHARS // unit_len))
    return text.endswith(text[-unit_len:] * repeats)


# (pinned by `test_stitch.py::test_a_decode_stuck_on_a_phrase_is_running_away`,
# `test_stitch.py::test_a_phrase_said_a_few_times_is_not_running_away`)
def is_running_away(text: str) -> bool:
    tail = text[-_RUNAWAY_REPEATS * _MAX_REPEAT_UNIT_CHARS * 2 :].lower()
    spoken = "".join(char for char in tail if char not in _COMPARE_STRIP)
    return bool(spoken) and any(
        _ends_repeating(spoken, n) for n in range(1, _MAX_REPEAT_UNIT_CHARS + 1)
    )


def collapse_repeats(text: str) -> str:
    return _REPEATED.sub(lambda run: run.group(1) * _MAX_CONSECUTIVE_REPEATS, text)


def collapse_word_repeats(words: list[str]) -> list[str]:
    keys = [_norm(word) for word in words]
    total = len(words)
    out: list[str] = []
    i = 0
    while i < total:
        collapsed = False
        for unit_len in range(1, _MAX_REPEAT_UNIT_WORDS + 1):
            if i + unit_len > total:
                break
            unit = keys[i : i + unit_len]
            reps = 1
            j = i + unit_len
            while keys[j : j + unit_len] == unit:
                reps += 1
                j += unit_len
            if reps > _MAX_CONSECUTIVE_REPEATS:
                out.extend(words[i : i + unit_len * _MAX_CONSECUTIVE_REPEATS])
                i = j
                collapsed = True
                break
        if not collapsed:
            out.append(words[i])
            i += 1
    return out


def _confirmed_prefix_len(confirmed: list[str], curr: list[str]) -> int:
    for k in range(min(len(confirmed), len(curr)), 0, -1):
        if all(_norm(a) == _norm(b) for a, b in zip(confirmed[-k:], curr[:k], strict=True)):
            return k
    return 0


def _redecode_len(residual: list[str], curr: list[str]) -> int:
    if not residual or not curr:
        return 0
    target = " ".join(_norm(w) for w in residual)
    best_k, best = 0, _REDECODE_RATIO
    for k in range(1, min(len(curr), len(residual) + 2) + 1):
        probe = " ".join(_norm(w) for w in curr[:k])
        ratio = SequenceMatcher(None, target, probe, autojunk=False).ratio()
        if ratio >= best:
            best_k, best = k, ratio
    return best_k


def _cut(confirmed: list[str], curr: list[str]) -> int:
    if not confirmed:
        return 0

    anchor = confirmed[-_ANCHOR_WORDS:]

    matcher = SequenceMatcher(
        # autojunk would discard the common words that hold an overlap together.
        None,
        [_norm(w) for w in anchor],
        [_norm(w) for w in curr],
        autojunk=False,
    )

    min_match = min(_MIN_MATCH_WORDS, len(curr))
    matching = [b for b in matcher.get_matching_blocks() if b.size]

    def covered(end: int) -> int:
        return sum(min(b.b + b.size, end) - b.b for b in matching if b.b < end)

    # (pinned by `test_stitch.py::test_a_single_spurious_word_match_does_not_reprint_everything`)
    blocks = [
        b
        for b in matching
        if b.size >= min_match and covered(b.b + b.size) >= _MIN_ANCHOR_COVERAGE * (b.b + b.size)
    ]
    if not blocks:
        return _confirmed_prefix_len(confirmed, curr)

    match = max(blocks, key=lambda b: b.b + b.size)
    end = match.b + match.size
    # (pinned by `test_stitch.py::test_a_re_decoded_confirmed_word_does_not_print_twice`)
    return end + _redecode_len(anchor[match.a + match.size :], curr[end:])


def _realign(pending: list[str], curr: list[str]) -> tuple[int, int]:
    matcher = SequenceMatcher(
        None, [_norm(w) for w in pending], [_norm(w) for w in curr], autojunk=False
    )
    floor = min(_MIN_REALIGN_WORDS, len(pending))
    blocks = [b for b in matcher.get_matching_blocks() if b.size >= floor]
    if not blocks:
        return 0, 0
    best = max(blocks, key=lambda b: b.size)
    offset = best.b - best.a
    return max(offset, 0), max(-offset, 0)


def _agreeing_prefix(earlier: list[str], candidate: list[str]) -> int:
    length = 0
    for old_word, new_word in zip(earlier, candidate, strict=False):
        if _norm(old_word) != _norm(new_word):
            break
        length += 1
    return length


class Stitcher:
    def __init__(self, hold_stops: bool = False) -> None:
        self.hold_stops = hold_stops
        self._last_word = ""
        self._last_word_decodes = 0
        self._confirmed: list[str] = []
        self._pending: list[str] = []
        self._earlier: list[list[str]] = []

    @property
    def pending(self) -> list[str]:
        return list(self._pending)

    def push(self, transcript: str) -> list[str]:
        # (pinned by `test_stitch.py::test_word_level_collapse_runs_before_stitching`)
        curr = collapse_word_repeats(collapse_repeats(transcript).split())
        # (pinned by `test_canary.py::test_characterization_a_looping_decode_is_dropped_whole`)
        if not curr or is_loop(" ".join(curr)):
            return []

        cut = _cut(self._confirmed, curr)
        if cut == 0 and self._confirmed and self._pending:
            # (pinned by `test_stitch.py::test_a_lost_anchor_realigns_on_the_pending_words_instead_of_stalling`)
            cut, drop = _realign(self._pending, curr)
            del self._pending[:drop]
            self._earlier = [tail[drop:] for tail in self._earlier]
        candidate = curr[cut:]

        agree_len = max((_agreeing_prefix(tail, candidate) for tail in self._earlier), default=0)

        if self._is_doubtful_stop(curr) and agree_len == len(candidate):
            agree_len = max(agree_len - 1, 0)

        newly_confirmed = candidate[:agree_len]
        self._pending = candidate[agree_len:]
        self._earlier = [tail[agree_len:] for tail in (*self._earlier, candidate)][
            -_LOOKBACK_DECODES:
        ]
        self._commit(newly_confirmed)
        return newly_confirmed

    # (pinned by `test_stitch.py::test_a_full_stop_at_the_window_edge_waits_for_a_third_decode`,
    # `test_stitch.py::test_a_full_stop_is_only_held_when_asked`)
    def _is_doubtful_stop(self, curr: list[str]) -> bool:
        last_word = _norm(curr[-1])
        same = last_word == self._last_word
        self._last_word, self._last_word_decodes = (
            last_word,
            self._last_word_decodes + 1 if same else 1,
        )
        ends_sentence = curr[-1].rstrip("\"'”’)").endswith((".", "?", "!"))
        return self.hold_stops and ends_sentence and self._last_word_decodes < _STOP_DECODES

    def flush(self) -> list[str]:
        tail, self._pending = self._pending, []
        self._commit(tail)
        return tail

    def _commit(self, words: list[str]) -> None:
        if not words:
            return
        self._confirmed.extend(words)
        del self._confirmed[:-_MAX_CONFIRMED_WORDS]
