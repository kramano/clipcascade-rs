# Build with the verified official release unpacked as ./ClipCascade in the context.
FROM python:3.12-bookworm@sha256:d1f53c761efb83cc3c238a8ee02e85384c7482f2b282fcbc817e5a38e3d55cd7
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    xvfb xclip xauth tcpdump tshark libglib2.0-0 libgl1 libxcb1 libopus-dev libvpx-dev pkg-config \
    && rm -rf /var/lib/apt/lists/*
COPY ClipCascade /opt/ClipCascade
RUN pip install --no-cache-dir -r /opt/ClipCascade/requirements.txt
# aiortc 1.10 accepts this version; the latest TLS dependency pair stalled DTLS.
# This constrains the runtime only; official release files stay byte-identical.
RUN pip install --no-cache-dir pyOpenSSL==24.3.0 cryptography==44.0.3 && pip check
ENV DISPLAY=:99 XDG_SESSION_TYPE=x11 PYTHONUNBUFFERED=1
WORKDIR /opt/ClipCascade
# Each container has its own X server, filesystem, profile, network and clipboard.
CMD ["sleep", "infinity"]
