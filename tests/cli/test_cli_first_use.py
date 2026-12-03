import pytest

import deslop


@pytest.mark.parametrize(
    "role", ["online input", "offline candidate", "offline original"]
)
def test_binary_input_explains_plain_text_recovery(role, tmp_path, capsys):
    binary = tmp_path / "document.bin"
    binary.write_bytes(b"\xff")
    source = tmp_path / "source.txt"
    source.write_text("A plain-text draft.")
    args = {
        "online input": [str(binary)],
        "offline candidate": [str(binary), "--check-against", str(source)],
        "offline original": [str(source), "--check-against", str(binary)],
    }
    assert deslop.main(args[role]) == 2
    output = capsys.readouterr()
    assert str(binary) in output.err and "UTF-8 plain-text file" in output.err
    assert output.out == ""


def test_help_gives_a_first_run_and_offline_example():
    help_text = deslop.build_parser().format_help()
    for phrase in (
        "uv run deslop.py --here",
        "edited.txt --check-against draft.txt",
        "Save or copy the result",
        "OPENROUTER_API_KEY",
    ):
        assert phrase in help_text
