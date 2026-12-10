# Build with the verified official release unpacked as ./ClipCascade in the context.
FROM python:3.12-bookworm@sha256:d1f53c761efb83cc3c238a8ee02e85384c7482f2b282fcbc817e5a38e3d55cd7
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    xvfb xclip xauth tcpdump tshark libglib2.0-0 libgl1 libxcb1 libopus-dev libvpx-dev pkg-config \
    && rm -rf /var/lib/apt/lists/*
COPY ClipCascade /opt/ClipCascade
RUN pip install --no-cache-dir -r /opt/ClipCascade/requirements.txt
# Test-only pins: the observed pyOpenSSL 26.5.1 / cryptography 51.0.1 pair
# stalled DTLS here; the exact root cause is unknown. This is not production
# dependency guidance. Official release files stay byte-identical.
RUN pip install --no-cache-dir pyOpenSSL==24.3.0 cryptography==44.0.3 && pip check
ENV DISPLAY=:99 XDG_SESSION_TYPE=x11 PYTHONUNBUFFERED=1
WORKDIR /opt/ClipCascade
# Each container has its own X server, filesystem, profile, network and clipboard.
CMD ["sleep", "infinity"]
