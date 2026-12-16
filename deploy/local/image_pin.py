"""Resolve a locally built provider to a manifest reference usable without a pull."""
import json
import re
import subprocess
import time


SHA256 = re.compile(r"sha256:[0-9a-f]{64}")
MANIFEST_TYPES = {
    "application/vnd.oci.image.index.v1+json",
    "application/vnd.oci.image.manifest.v1+json",
    "application/vnd.docker.distribution.manifest.list.v2+json",
    "application/vnd.docker.distribution.manifest.v2+json",
}
# Official multi-platform Distribution registry, used only on the daemon's loopback.
REGISTRY = "registry:3@sha256:478f5cb50b0be69cec368703677c25cfc92f69b47dc35ad0d79f797f461f00d2"


def candidates(image, repository):
    descriptor = image.get("Descriptor") or {}
    digest = descriptor.get("digest")
    if descriptor.get("mediaType") in MANIFEST_TYPES and isinstance(digest, str) and SHA256.fullmatch(digest):
        yield f"{repository}@{digest}"

    for reference in image.get("RepoDigests") or []:
        name, _, digest = reference.partition("@")
        if name.removeprefix("docker.io/library/") != repository:
            continue
        if SHA256.fullmatch(digest):
            yield reference


def provider_pin(tag, run):
    def inspect(reference):
        return json.loads(run("docker", "image", "inspect", reference, capture_output=True).stdout)[0]

    image = inspect(tag)
    repository, _, version = tag.rpartition(":")
    image_id = image["Id"]
    if not SHA256.fullmatch(image_id):
        raise RuntimeError("Docker returned an invalid provider image ID")

    def resolved(details, repo):
        for reference in candidates(details, repo):
            try:
                actual = inspect(reference)
            except subprocess.CalledProcessError:
                continue
            if actual["Id"] == image_id:
                return reference
        return None

    pin = resolved(image, repository)
    if pin:
        return pin

    # A classic image store can describe a local build by config ID alone. Give
    # that exact image a distribution manifest through a disposable loopback registry.
    # Use the daemon's loopback: on Desktop a port published to the operator's
    # loopback can be unreachable from the engine inside its VM.
    container = run("docker", "run", "-d", "--network", "host", "-e", "REGISTRY_HTTP_ADDR=127.0.0.1:0",
                    "-e", "REGISTRY_LOG_FORMATTER=json", REGISTRY,
                    capture_output=True, text=True).stdout.strip()
    try:
        endpoint = registry_endpoint(container, run)
        local_repo = f"{endpoint}/{repository}"
        local_tag = f"{local_repo}:{version}"
        run("docker", "image", "tag", image_id, local_tag)
        run("docker", "image", "push", local_tag)
        # Pull also records the canonical reference in stores that only recorded a tag.
        run("docker", "image", "pull", local_tag)
        pin = resolved(inspect(local_tag), local_repo)
        if not pin:
            raise RuntimeError("Local registry did not produce a resolvable provider manifest digest")
        return pin
    finally:
        run("docker", "rm", "-f", "-v", container, stdout=subprocess.DEVNULL)


def registry_endpoint(container, run):
    deadline = time.monotonic() + 20
    while time.monotonic() < deadline:
        logs = run("docker", "logs", container, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        for line in logs.stdout.splitlines():
            if line.startswith("{"):
                match = re.fullmatch(r"listening on (127\.0\.0\.1:[0-9]+)", json.loads(line).get("msg", ""))
                if match:
                    return match[1]
        time.sleep(.2)
    raise RuntimeError("Test registry did not report its loopback listener")
