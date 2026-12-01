cbuffer Params : register(b0) { uint entries; uint capacity; };
ByteAddressBuffer captured : register(t0);
ByteAddressBuffer layout : register(t1); // captured byte offset, unique reference slot, was cached (0/1), reserved
RWByteAddressBuffer previous : register(u0);
RWByteAddressBuffer packet : register(u1);
RWByteAddressBuffer outputCount : register(u2);
groupshared uint groupCount;
groupshared uint groupStart;

[RootSignature("RootConstants(num32BitConstants=2,b0),SRV(t0),SRV(t1),UAV(u0),UAV(u1),UAV(u2)")]
[numthreads(128,1,1)]
void main(uint3 id:SV_DispatchThreadID, uint lane:SV_GroupIndex) {
    // Every selected piece is a full aligned 64 KiB. One thread owns each 32-byte lane.
    uint item=id.x/2048, local=(id.x%2048)*32;
    uint4 map=layout.Load4(item*16);
    uint capturedAt=map.x+local, referenceAt=map.y*65536+local;
    uint4 a=captured.Load4(capturedAt), b=captured.Load4(capturedAt+16);
    bool dirty=false;
    if(map.z!=0) dirty=any(previous.Load4(referenceAt)!=a) || any(previous.Load4(referenceAt+16)!=b);
    previous.Store4(referenceAt,a); previous.Store4(referenceAt+16,b);
    if(lane==0) groupCount=0;
    GroupMemoryBarrierWithGroupSync();
    uint index=0;
    if(dirty) InterlockedAdd(groupCount,1,index);
    GroupMemoryBarrierWithGroupSync();
    if(lane==0) {
        groupStart=0;
        if(groupCount) outputCount.InterlockedAdd(0,groupCount,groupStart);
    }
    GroupMemoryBarrierWithGroupSync();
    if(dirty && groupStart+index<capacity) {
        uint offset=(groupStart+index)*36;
        packet.Store(offset,id.x);
        packet.Store4(offset+4,a);packet.Store4(offset+20,b);
    }
}
