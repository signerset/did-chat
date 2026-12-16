"""Regression cases for the two Docker image stores used by stack acceptance."""
import json
from pathlib import Path
import subprocess
import sys
import unittest
from unittest.mock import Mock

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "deploy/local"))
from image_pin import candidates, provider_pin

REPO = "didchat-provider"
TAG = REPO + ":test"
CONFIG = "sha256:" + "1" * 64
DIGEST = "sha256:" + "2" * 64
PIN = REPO + "@" + DIGEST


class PinTests(unittest.TestCase):
    def test_descriptor_and_legacy_repo_digests(self):
        for fields, expected in [
            ({"Descriptor": {"mediaType": "application/vnd.oci.image.index.v1+json", "digest": DIGEST}}, PIN),
            ({"RepoDigests": ["unrelated@" + DIGEST, PIN]}, PIN),
            # Some containerd engines report the manifest/index digest as Id too.
            ({"RepoDigests": [REPO + "@" + CONFIG]}, REPO + "@" + CONFIG),
            ({"Descriptor": None, "RepoDigests": ["docker.io/library/" + PIN]}, "docker.io/library/" + PIN),
        ]:
            with self.subTest(fields=fields):
                run = Mock(side_effect=[
                    Mock(stdout=json.dumps([{"Id": CONFIG, **fields}])),
                    Mock(stdout=json.dumps([{"Id": CONFIG}])),
                ])
                self.assertEqual(provider_pin(TAG, run), expected)
                self.assertEqual(run.call_args.args, ("docker", "image", "inspect", expected))

    def test_config_and_foreign_or_malformed_digests_are_never_pins(self):
        for fields in [{}, {"RepoDigests": []}, {"RepoDigests": None},
                       {"Descriptor": {"digest": CONFIG, "mediaType": "application/vnd.oci.image.config.v1+json"}},
                       {"Descriptor": {"digest": "sha256:short"}, "RepoDigests": ["elsewhere/" + PIN]}]:
            with self.subTest(fields=fields):
                self.assertEqual(list(candidates({"Id": CONFIG, **fields}, REPO)), [])

    def test_stale_descriptor_does_not_override_a_resolvable_repo_digest(self):
        stale = "sha256:" + "4" * 64
        image = {"Id": CONFIG, "RepoDigests": [PIN],
                 "Descriptor": {"mediaType": "application/vnd.oci.image.manifest.v1+json", "digest": stale}}
        for lookup in [subprocess.CalledProcessError(1, "inspect"), Mock(stdout=json.dumps([{"Id": stale}]))]:
            run = Mock(side_effect=[Mock(stdout=json.dumps([image])), lookup, Mock(stdout=json.dumps([image]))])
            self.assertEqual(provider_pin(TAG, run), PIN)

    def test_classic_local_build_requires_resolvable_registry_manifest(self):
        local_repo = "127.0.0.1:34567/" + REPO
        local_tag = local_repo + ":test"
        local_pin = local_repo + "@" + DIGEST
        for resolved_id in (CONFIG, "sha256:" + "3" * 64):
            with self.subTest(resolved_id=resolved_id):
                def docker(*command, **kwargs):
                    if command[1] == "run":
                        self.assertIn("REGISTRY_HTTP_ADDR=127.0.0.1:0", command)
                        return Mock(stdout="registry")
                    if command[1] == "logs":
                        return Mock(stdout=json.dumps({"msg": "listening on 127.0.0.1:34567"}))
                    if command[1:3] == ("image", "inspect"):
                        records = {TAG: {"Id": CONFIG, "RepoDigests": []},
                                   local_tag: {"Id": CONFIG, "RepoDigests": [local_pin]},
                                   local_pin: {"Id": resolved_id}}
                        return Mock(stdout=json.dumps([records[command[3]]]))
                run = Mock(side_effect=docker)
                if resolved_id == CONFIG:
                    self.assertEqual(provider_pin(TAG, run), local_pin)
                else:
                    with self.assertRaisesRegex(RuntimeError, "resolvable"):
                        provider_pin(TAG, run)
                run.assert_any_call("docker", "image", "tag", CONFIG, local_tag)
                run.assert_any_call("docker", "image", "push", local_tag)
                run.assert_any_call("docker", "image", "pull", local_tag)
                run.assert_called_with("docker", "rm", "-f", "-v", "registry", stdout=subprocess.DEVNULL)


if __name__ == "__main__":
    unittest.main()
