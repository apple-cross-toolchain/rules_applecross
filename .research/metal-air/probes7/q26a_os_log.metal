// an os_log object at program scope and a log_debug call on a rare path (MLX's binary_ops.h)
#include <metal_stdlib>
#include <metal_logging>
using namespace metal;
constant os_log logger("mlx", "probe");
kernel void k(device int *o [[buffer(0)]], uint i [[thread_position_in_grid]]) {
  if (o[i] < 0) {
    logger.log_debug("bad value %d at %u", o[i], i);
  }
  o[i] = o[i] + 1;
}
