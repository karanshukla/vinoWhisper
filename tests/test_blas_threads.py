"""OpenBLAS reads its thread count once, when numpy loads, so the package has to
set it on import, in a fresh process."""

import os
import subprocess
import sys


def _threads_after_import(**env):
    clean = {k: v for k, v in os.environ.items() if k != "OPENBLAS_NUM_THREADS"}
    code = (
        "import sys, os, vinowhisper; assert 'numpy' not in sys.modules;"
        "print(os.environ['OPENBLAS_NUM_THREADS'])"
    )
    done = subprocess.run(
        [sys.executable, "-c", code], env=clean | env, capture_output=True, text=True, check=True
    )
    return done.stdout.strip()


def test_importing_vinowhisper_keeps_openblas_to_one_thread():
    assert _threads_after_import() == "1"


def test_a_thread_count_the_user_set_is_kept():
    assert _threads_after_import(OPENBLAS_NUM_THREADS="3") == "3"
