// the default log and its levels
#include <metal_stdlib>
#include <metal_logging>
using namespace metal;
kernel void k(device int *o [[buffer(0)]], uint i [[thread_position_in_grid]]) {
  if (o[i] < 0) {
    os_log_default.log("v %d", o[i]);
    os_log_default.log_info("i %u", i);
    os_log_default.log_error("e %f", float(o[i]));
  }
}
