"""The Rust switch in sift_osint._rs, and the sift_rs bridge behind it.

Most of these run without the extension: the missing and broken cases are the
ones every install without Rust lives in, so they are simulated rather than
skipped. `sys.modules[name] = None` makes `import sift_rs` fail exactly as an
absent extension does, and a fake module stands in for builds that provide a
given set of features. Only the last class needs a real build, and skips
without one.
"""

from __future__ import annotations

import importlib
import os
import sys
import types
import warnings

import pytest

from sift_osint import _rs


@pytest.fixture(autouse=True)
def switch_starts_off(monkeypatch):
    # These tests set the switch themselves, so they must start from "off"
    # even under `tox -e rs`, which passes --sift-rs=all for the whole suite.
    monkeypatch.delenv("SIFT_RS", raising=False)
    _rs.reset_cache()


@pytest.fixture
def no_extension(monkeypatch):
    monkeypatch.setitem(sys.modules, "sift_rs", None)


def install_fake_extension(monkeypatch, features):
    fake = types.ModuleType("sift_rs")
    fake.__version__ = "0.0.0-test"
    fake.features = lambda: list(features)
    monkeypatch.setitem(sys.modules, "sift_rs", fake)
    return fake


def decide_quietly(name):
    """rust_enabled(name), failing the test if it warns."""
    with warnings.catch_warnings():
        warnings.simplefilter("error")
        return _rs.rust_enabled(name)


class TestSwitchOff:
    def test_off_by_default(self):
        assert decide_quietly("detection") is False
        assert _rs.rust_module() is None

    def test_off_never_imports_the_extension(self, monkeypatch):
        # "Off" must mean the extension might as well not be installed,
        # including its import side effects.
        def refuse(name, *args, **kwargs):
            raise AssertionError(f"imported {name} with the switch off")

        monkeypatch.setattr(importlib, "import_module", refuse)
        install_fake_extension(monkeypatch, ["detection"])
        assert decide_quietly("detection") is False
        assert _rs.rust_module() is None

    @pytest.mark.parametrize("value", ["", " , ,"])
    def test_empty_value_is_off(self, monkeypatch, value):
        install_fake_extension(monkeypatch, ["detection"])
        monkeypatch.setenv("SIFT_RS", value)
        assert decide_quietly("detection") is False

    def test_shell_value_does_not_reach_tests(self):
        # The autouse isolated_user_state fixture clears both spellings, so a
        # developer's exported SIFT_RS cannot change what the gate tests. (SIFT_RS
        # itself may be set here, but only by `pytest --sift-rs`.)
        assert "SHERLOCK_RS" not in os.environ


class TestExtensionMissing:
    def test_all_is_silently_off(self, monkeypatch, no_extension):
        monkeypatch.setenv("SIFT_RS", "all")
        assert decide_quietly("detection") is False
        assert _rs.rust_module() is None

    def test_explicit_name_warns_once(self, monkeypatch, no_extension):
        monkeypatch.setenv("SIFT_RS", "detection")
        with pytest.warns(RuntimeWarning, match="'detection'.*not installed") as caught:
            assert _rs.rust_enabled("detection") is False
        assert len(caught) == 1
        # Cached: asking again, for any name, does not warn again.
        assert decide_quietly("detection") is False
        assert decide_quietly("database") is False

    def test_one_warning_per_name(self, monkeypatch, no_extension):
        monkeypatch.setenv("SIFT_RS", "detection,database")
        with pytest.warns(RuntimeWarning) as caught:
            _rs.rust_enabled("detection")
        assert sorted(str(w.message).split("'")[1] for w in caught) == [
            "database",
            "detection",
        ]

    def test_reset_cache_rereads_the_switch(self, monkeypatch, no_extension):
        monkeypatch.setenv("SIFT_RS", "all")
        assert decide_quietly("detection") is False
        install_fake_extension(monkeypatch, ["detection"])
        assert decide_quietly("detection") is False  # still cached
        _rs.reset_cache()
        assert decide_quietly("detection") is True


class TestExtensionBroken:
    @pytest.mark.parametrize(
        "error",
        [ImportError("DLL load failed"), RuntimeError("boom"), BaseException("panic")],
        ids=["import-error", "exception", "base-exception"],
    )
    def test_failed_import_is_off_and_never_raises(self, monkeypatch, error):
        # BaseException stands in for PyO3's PanicException, which a Rust panic
        # during module init raises and which is not an Exception subclass.
        def fail(name, *args, **kwargs):
            raise error

        monkeypatch.setattr(importlib, "import_module", fail)
        monkeypatch.setenv("SIFT_RS", "all")
        assert decide_quietly("detection") is False
        assert _rs.rust_module() is None

    def test_failed_import_warns_for_explicit_names(self, monkeypatch):
        def fail(name, *args, **kwargs):
            raise RuntimeError("boom")

        monkeypatch.setattr(importlib, "import_module", fail)
        monkeypatch.setenv("SIFT_RS", "detection")
        with pytest.warns(RuntimeWarning, match="failed to import"):
            assert _rs.rust_enabled("detection") is False

    def test_failing_features_is_off(self, monkeypatch):
        fake = install_fake_extension(monkeypatch, [])

        def fail():
            raise RuntimeError("boom")

        fake.features = fail
        monkeypatch.setenv("SIFT_RS", "detection")
        with pytest.warns(RuntimeWarning, match=r"features\(\) failed"):
            assert _rs.rust_enabled("detection") is False


class TestExtensionPresent:
    def test_requested_and_provided_is_on(self, monkeypatch):
        fake = install_fake_extension(monkeypatch, ["detection"])
        monkeypatch.setenv("SIFT_RS", "detection")
        assert decide_quietly("detection") is True
        assert _rs.rust_module() is fake

    def test_provided_but_not_requested_stays_python(self, monkeypatch):
        install_fake_extension(monkeypatch, ["detection", "database"])
        monkeypatch.setenv("SIFT_RS", "detection")
        assert decide_quietly("database") is False

    def test_all_means_whatever_this_build_provides(self, monkeypatch):
        install_fake_extension(monkeypatch, ["detection"])
        monkeypatch.setenv("SIFT_RS", "all")
        assert decide_quietly("detection") is True
        # Not ported in this build: Python, and no warning, because `all`
        # asked for nothing in particular.
        assert decide_quietly("database") is False

    def test_unported_explicit_name_warns(self, monkeypatch):
        install_fake_extension(monkeypatch, ["detection"])
        monkeypatch.setenv("SIFT_RS", "detction")
        with pytest.warns(RuntimeWarning, match="'detction'.*does not provide it"):
            assert _rs.rust_enabled("detection") is False

    def test_value_is_case_and_space_insensitive(self, monkeypatch):
        install_fake_extension(monkeypatch, ["detection", "database"])
        monkeypatch.setenv("SIFT_RS", " Detection , DATABASE ")
        assert decide_quietly("detection") is True
        assert decide_quietly("database") is True

    def test_legacy_spelling_is_honoured(self, monkeypatch):
        install_fake_extension(monkeypatch, ["detection"])
        monkeypatch.setenv("SHERLOCK_RS", "detection")
        assert decide_quietly("detection") is True

    def test_new_spelling_wins_over_legacy(self, monkeypatch):
        install_fake_extension(monkeypatch, ["detection", "database"])
        monkeypatch.setenv("SIFT_RS", "database")
        monkeypatch.setenv("SHERLOCK_RS", "detection")
        assert decide_quietly("detection") is False
        assert decide_quietly("database") is True


class TestRealExtension:
    """Against the built crates/sift-py. Skipped when it is not installed."""

    def test_version_is_a_string(self):
        sift_rs = pytest.importorskip("sift_rs")
        assert isinstance(sift_rs.__version__, str)
        assert sift_rs.__version__

    def test_features_is_a_list_of_strings(self):
        sift_rs = pytest.importorskip("sift_rs")
        features = sift_rs.features()
        assert isinstance(features, list)
        assert all(isinstance(name, str) for name in features)

    def test_features_returns_a_fresh_list(self):
        sift_rs = pytest.importorskip("sift_rs")
        sift_rs.features().append("tampered")
        assert "tampered" not in sift_rs.features()

    def test_switch_agrees_with_the_build(self, monkeypatch):
        sift_rs = pytest.importorskip("sift_rs")
        monkeypatch.setenv("SIFT_RS", "all")
        assert _rs.rust_module() is sift_rs
        for name in sift_rs.features():
            assert decide_quietly(name) is True
        assert decide_quietly("not-a-module") is False
