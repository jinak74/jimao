#[cfg(feature = "debug-tools")]
pub(crate) type DebugTools = crate::sim::cheats::DebugToolsState;
#[cfg(not(feature = "debug-tools"))]
pub(crate) type DebugTools = ();

#[cfg(feature = "phobos")]
pub(crate) type ReflectedWarhead = Option<crate::sim::intern::InternedId>;
#[cfg(not(feature = "phobos"))]
pub(crate) type ReflectedWarhead = ();

#[cfg(any(test, feature = "test-support"))]
pub(crate) type LifecycleTestEvents = Vec<super::LifecycleTestEvent>;
#[cfg(not(any(test, feature = "test-support")))]
pub(crate) type LifecycleTestEvents = ();

#[cfg(test)]
pub(crate) type ReceiverFixture = Option<crate::sim::combat::receiver_fixture::FixturePolicy>;
#[cfg(not(test))]
pub(crate) type ReceiverFixture = ();

#[cfg(any(test, feature = "test-support"))]
pub(crate) type FrameStepTrace = Vec<super::master_frame::FrameStep>;
#[cfg(not(any(test, feature = "test-support")))]
pub(crate) type FrameStepTrace = ();

#[cfg(any(test, feature = "test-support"))]
pub(crate) type HouseAiActivationOrderTestTrace = Vec<super::HouseAiActivationOrderTestEvent>;
#[cfg(not(any(test, feature = "test-support")))]
pub(crate) type HouseAiActivationOrderTestTrace = ();

#[cfg(feature = "phobos")]
pub(crate) type WarheadAnimRuntime = crate::sim::warhead_anim::WarheadAnimRuntime;
#[cfg(not(feature = "phobos"))]
pub(crate) type WarheadAnimRuntime = ();

#[cfg(any(test, feature = "test-support"))]
pub(crate) type BaleEvents = Vec<crate::sim::components::BaleDepositEvent>;
#[cfg(not(any(test, feature = "test-support")))]
pub(crate) type BaleEvents = ();

#[cfg(any(test, feature = "test-support"))]
pub(crate) type BunkerWallEvents = Vec<crate::sim::components::BunkerWallAnimEvent>;
#[cfg(not(any(test, feature = "test-support")))]
pub(crate) type BunkerWallEvents = ();

#[cfg(feature = "phobos")]
pub(crate) type PhobosLimboControl = crate::sim::house_tracking::PhobosLimboControl;
#[cfg(not(feature = "phobos"))]
pub(crate) type PhobosLimboControl = ();
