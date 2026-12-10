"""Independent runtime diagnostic; never counted as a stock-client result."""
import asyncio
import logging
from aiortc import RTCPeerConnection, RTCConfiguration

async def main():
    a = RTCPeerConnection(RTCConfiguration(iceServers=[]))
    b = RTCPeerConnection(RTCConfiguration(iceServers=[]))
    opened = asyncio.Event()
    dc = a.createDataChannel('diagnostic')
    dc.on('open', opened.set)
    try:
        await a.setLocalDescription(await a.createOffer())
        await b.setRemoteDescription(a.localDescription)
        await b.setLocalDescription(await b.createAnswer())
        await a.setRemoteDescription(b.localDescription)
        try:
            await asyncio.wait_for(opened.wait(), 10)
            print('RUNTIME_PROBE_OPEN')
        except asyncio.TimeoutError:
            print('RUNTIME_PROBE_TIMEOUT', a.connectionState, b.connectionState, dc.readyState)
            return 1
    finally:
        await a.close()
        await b.close()

logging.basicConfig(level=logging.WARNING)
logging.getLogger("aiortc.rtcdtlstransport").setLevel(logging.DEBUG)
raise SystemExit(asyncio.run(main()) or 0)
