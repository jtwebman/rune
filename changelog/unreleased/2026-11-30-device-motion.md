- **Views can read the device's tilt.** `Cx::device_motion(rate_hz, smoothing)` returns the
  latest accelerometer reading as a `DeviceMotion` (gravity in g on the screen's axes, as
  Android reports it), smoothed one pole, and asks the host to run the sensor while a view keeps
  asking. iOS pulls it from `CMMotionManager` each `LayerHost::frame` and keeps frames coming at
  the asked rate; Android's `RuneView` registers a `SensorManager` accelerometer listener at that
  rate and feeds readings back through `nativeMotion`. Desktop, web and tvOS have no sensor and
  return `None`: an app maps the pointer with `DeviceMotion::tilted` there. Hosts and tests
  inject readings with `Runtime::push_device_motion`, and `Runtime::device_motion_rate` says what
  rate the views want.
