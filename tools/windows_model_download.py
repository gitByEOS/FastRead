#!/usr/bin/env python3
"""验证 Windows 自动换行检出及模型下载契约，不连接外部服务。"""

import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


PROJECT_DIR = Path(__file__).resolve().parent.parent
MODEL_NAME = "test-model.gguf"
PAYLOAD = b"FastRead model download fixture\n"


class ModelDownloadTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="fastread download test-")
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.repository = self.root / "repository"
        self.repository.mkdir()
        self.checkout = self.root / "checkout"
        self.environment = os.environ.copy()
        self.environment.update({"GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull})
        self.run_git("init", "--quiet")
        tools = self.repository / "tools"
        tools.mkdir()
        attributes = PROJECT_DIR / ".gitattributes"
        if attributes.exists():
            shutil.copyfile(attributes, self.repository / ".gitattributes")
        # 模拟来自 Windows 编辑器的 CRLF，再由 Git 按仓库属性检出
        script = (PROJECT_DIR / "tools/download_mili.sh").read_bytes().replace(b"\r\n", b"\n")
        (tools / "download_mili.sh").write_bytes(script.replace(b"\n", b"\r\n"))
        digest = hashlib.sha256(PAYLOAD).hexdigest()
        (tools / "mili-models.sha256").write_bytes(f"{digest} models/{MODEL_NAME}\r\n".encode())
        self.run_git("add", ".")
        self.checkout.mkdir()
        self.run_git("checkout-index", "--all", f"--prefix={self.checkout.as_posix()}/")
        shell_path = self.run_git("var", "GIT_SHELL_PATH").stdout.decode().strip()
        self.bash = Path(shell_path).with_name("bash" + Path(shell_path).suffix)
        if not self.bash.is_file():
            raise RuntimeError(f"Git Bash 不存在：{self.bash}")
        self.fixture = self.checkout / "model.fixture"
        self.fixture.write_bytes(PAYLOAD)
        self.log = self.checkout / "curl.log"
        self.scratch = self.checkout / "scratch"
        self.scratch.mkdir()
        self.model = self.checkout / "models/mili-tts" / MODEL_NAME

    def run_git(self, *arguments):
        return subprocess.run(
            ["git", "-c", "core.autocrlf=true", "-c", "core.safecrlf=false", *arguments],
            cwd=self.repository, env=self.environment, capture_output=True, check=True,
        )

    def download(self):
        # 伪下载与真实脚本处于同一 Bash，路径统一由该 Shell 解释
        command = r'''set -euo pipefail
export TMPDIR=scratch
curl() {
    local output="" argument
    while (( $# )); do
        argument="$1"
        case "$argument" in
            https://*)
                if [[ "$argument" == *$'\r'* ]]; then
                    printf 'URL包含回车\n' >&2
                    return 3
                fi
                printf '%s\n' "$argument" >> curl.log
                ;;
            -o)
                shift
                output="$1"
                ;;
        esac
        shift
    done
    [[ -n "$output" ]]
    cp model.fixture "$output"
}
source tools/download_mili.sh
'''
        return subprocess.run(
            [str(self.bash), "--noprofile", "--norc", "-c", command], cwd=self.checkout,
            env=self.environment, capture_output=True, timeout=30,
        )

    def download_output(self, result):
        return (
            f"退出码：{result.returncode}\n"
            f"stdout：{result.stdout.decode(errors='replace')}\n"
            f"stderr：{result.stderr.decode(errors='replace')}"
        )

    def assert_download_succeeded(self, result):
        self.assertEqual(result.returncode, 0, self.download_output(result))
        self.assertEqual(self.model.read_bytes(), PAYLOAD)
        self.assertNotIn(b"\r", self.log.read_bytes())
        self.assertIn(f"/models/{MODEL_NAME}\n".encode(), self.log.read_bytes())

    def test_windows_checkout_keeps_scripts_and_checksums_lf(self):
        for name in ["download_mili.sh", "mili-models.sha256"]:
            with self.subTest(name=name):
                self.assertNotIn(b"\r", (self.checkout / "tools" / name).read_bytes())

    def test_download_and_verified_cache(self):
        self.assert_download_succeeded(self.download())
        requests = self.log.read_bytes()
        self.fixture.unlink()
        result = self.download()
        self.assertEqual(result.returncode, 0, self.download_output(result))
        self.assertEqual(self.log.read_bytes(), requests)
        self.assertEqual(self.model.read_bytes(), PAYLOAD)

    def test_invalid_download_does_not_publish_model(self):
        self.fixture.write_bytes(b"corrupted model")
        result = self.download()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("模型校验失败".encode(), result.stderr, self.download_output(result))
        self.assertFalse(self.model.exists())
        self.assertEqual(list(self.scratch.iterdir()), [])

    def test_corrupted_cache_is_replaced_only_after_verification(self):
        self.model.parent.mkdir(parents=True)
        self.model.write_bytes(b"old corrupted model")
        self.fixture.write_bytes(b"new corrupted model")
        self.assertNotEqual(self.download().returncode, 0)
        self.assertEqual(self.model.read_bytes(), b"old corrupted model")
        self.fixture.write_bytes(PAYLOAD)
        self.assert_download_succeeded(self.download())


if __name__ == "__main__":
    unittest.main(verbosity=2)
