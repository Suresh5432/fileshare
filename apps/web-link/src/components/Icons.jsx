const Line = ({ width = 2, children, ...rest }) => (
  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={width} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" {...rest}>
    {children}
  </svg>
);

export const HomeIcon = () => <Line><path d="M4 11.5 12 5l8 6.5V19a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 19z" /></Line>;
export const SendIcon = (props) => <Line {...props}><path d="M12 16V4m0 0L7 9m5-5 5 5M5 20h14" /></Line>;
export const ReceiveIcon = (props) => <Line {...props}><path d="M12 4v12m0 0 5-5m-5 5-5-5M5 20h14" /></Line>;
export const DevicesIcon = () => <Line><rect x="3" y="5" width="12" height="9" rx="2" /><path d="M7 18h4" /><rect x="16" y="9" width="5" height="10" rx="1.5" /></Line>;
export const NearbyIcon = () => <Line><path d="M12 13.5v7M6.3 16.2a7.5 7.5 0 1 1 11.4 0M9.2 13.8a3.6 3.6 0 1 1 5.6 0" /><circle cx="12" cy="11.4" r="0.6" /></Line>;
export const SettingsIcon = () => <Line><path d="M4 7h10M18 7h2M4 17h2M10 17h10" /><circle cx="16" cy="7" r="2" /><circle cx="8" cy="17" r="2" /></Line>;
export const LockIcon = () => <Line><rect x="5" y="11" width="14" height="9" rx="2.5" /><path d="M8 11V8a4 4 0 0 1 8 0v3" /></Line>;
export const LinkIcon = () => <Line><path d="M9.5 14.5 14.5 9.5" /><path d="M11 6.5 13 4.6a4.2 4.2 0 0 1 6 6L17 12.5" /><path d="M13 17.5 11 19.4a4.2 4.2 0 0 1-6-6L7 11.5" /></Line>;
export const BrowserIcon = () => <Line><rect x="3" y="5" width="18" height="14" rx="3" /><path d="M3 9.5h18M6.5 7.3h.01" /></Line>;
export const PauseIcon = () => <Line><circle cx="12" cy="12" r="8.5" /><path d="M10 9v6M14 9v6" /></Line>;
export const SearchIcon = () => <Line><circle cx="11" cy="11" r="6" /><path d="m15.5 15.5 4 4" /></Line>;
export const MoreIcon = () => <Line width={3}><path d="M6 12h.01M12 12h.01M18 12h.01" /></Line>;
export const BellIcon = () => <Line><path d="M6 16.500V11a6 6 0 0 1 12 0v5.500l1.500 1.500h-15zM10 20.500a2.200 2.200 0 0 0 4 0" /></Line>;
export const AttachIcon = () => <Line><path d="m19 11.500-7.400 7.400a4.600 4.600 0 0 1-6.500-6.500l7.800-7.800a3 3 0 0 1 4.300 4.300l-7.700 7.700a1.500 1.500 0 0 1-2.100-2.100l7-7" /></Line>;
/// The arrows of `logo.svg`.
export const HubIcon = () => <Line width={2.3}><path d="M18.2 6H8.6a2.9 2.9 0 0 0 0 6h6.8a2.9 2.9 0 0 1 0 6H5.8M15.6 3.2L18.4 6l-2.8 2.8M8.4 15.2L5.6 18l2.8 2.8" /></Line>;
export const ThemeIcon = () => <Line><circle cx="12" cy="12" r="8" /><path d="M12 4a8 8 0 0 1 0 16z" fill="currentColor" /></Line>;

/// A circle that closes and a tick that draws itself, once it is shown.
export const Check = () => (
  <svg className="check" viewBox="0 0 52 52" aria-hidden="true">
    <circle cx="26" cy="26" r="23" pathLength="1" />
    <path d="M15 27l8 8 15-17" pathLength="1" />
  </svg>
);

export const ChatIcon = () => <Line><path d="M5 5h14a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-7l-4.5 3.5V17H5a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2z" /></Line>;
export const PersonIcon = () => <Line><circle cx="12" cy="8.5" r="3.8" /><path d="M4.5 20a7.5 7.5 0 0 1 15 0" /></Line>;
export const AddPersonIcon = () => <Line><circle cx="10" cy="8.5" r="3.8" /><path d="M3 20a7 7 0 0 1 12.5-4.3M18.5 14.5v6M15.5 17.5h6" /></Line>;
export const GroupIcon = () => <Line><circle cx="9" cy="8.5" r="3.5" /><path d="M2.5 19.5a6.5 6.5 0 0 1 13 0M15.5 5.3a3.5 3.5 0 0 1 0 6.4M18 14.3a6.5 6.5 0 0 1 3.5 5.2" /></Line>;
export const AlertIcon = () => <Line><path d="M12 4 2.8 19.5h18.4zM12 10v4.5M12 17h.01" /></Line>;
export const ClockIcon = () => <Line><circle cx="12" cy="12" r="8" /><path d="M12 7.5V12l3 2" /></Line>;
export const Tick = () => <Line width={2.6}><path d="m5 12.5 4.5 4.5L19 7.5" /></Line>;
/// Seen: two ticks.
export const Ticks = () => <Line width={2.4}><path d="m2 12.500 4.500 4.500L16 7.500M11.500 16l1 1L22 7.500" /></Line>;
export const SmileIcon = () => <Line><circle cx="12" cy="12" r="8.500" /><path d="M8.500 14q3.500 4 7 0M9 9.500v.5M15 9.500v.5" /></Line>;
export const GlobeIcon = () => <Line><circle cx="12" cy="12" r="8.500" /><path d="M3.500 12h17M12 3.500c5 5 5 12 0 17M12 3.500c-5 5-5 12 0 17" /></Line>;
export const ForwardIcon = () => <Line width={2.4}><path d="M5 12h14m-5.5-5.5L19 12l-5.5 5.5" /></Line>;
export const BackIcon = () => <Line width={2.4}><path d="M19 12H5m5.5-5.5L5 12l5.5 5.5" /></Line>;
