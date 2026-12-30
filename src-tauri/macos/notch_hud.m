#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>
#import <math.h>
#import <stdbool.h>
#import <stdint.h>

typedef void (*PerchNotchActionCallback)(int32_t action);

static const int32_t kActionOpen = 1;
static const int32_t kActionMark = 2;
static const int32_t kActionStop = 3;

static const CGFloat kCompactWingPadding = 66.0;
static const CGFloat kFloatingCompactWidth = 156.0;
static const CGFloat kFloatingCompactHeight = 34.0;
static const CGFloat kFloatingExpandedWidth = 360.0;
static const CGFloat kFloatingExpandedHeight = 134.0;
static const CGFloat kExpandedMinWidth = 408.0;
static const CGFloat kExpandedBodyHeight = 104.0;
static const NSInteger kCompactBarCount = 5;
static const NSInteger kExpandedBarCount = 12;

@interface PerchNotchPanel : NSPanel
@end

@implementation PerchNotchPanel
- (BOOL)canBecomeKeyWindow {
    return NO;
}
- (BOOL)canBecomeMainWindow {
    return NO;
}
@end

@interface PerchNotchContentView : NSView
@property(nonatomic, copy) void (^onHoverChanged)(BOOL hovering);
@property(nonatomic, copy) void (^onCompactClick)(void);
@property(nonatomic, copy) void (^onDragDelta)(CGFloat dx, CGFloat dy);
@property(nonatomic, copy) void (^onDragEnd)(void);
@property(nonatomic, assign) BOOL expanded;
@property(nonatomic, assign) BOOL draggable;
@property(nonatomic, assign) NSPoint dragStartScreen;
@property(nonatomic, assign) NSPoint dragLastScreen;
@property(nonatomic, assign) BOOL isDragging;
@property(nonatomic, strong) NSTrackingArea *trackingArea;
@end

@implementation PerchNotchContentView

- (BOOL)isFlipped {
    return YES;
}

- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (self.trackingArea) {
        [self removeTrackingArea:self.trackingArea];
    }
    NSTrackingAreaOptions opts = NSTrackingMouseEnteredAndExited |
                                 NSTrackingActiveAlways |
                                 NSTrackingInVisibleRect;
    self.trackingArea = [[NSTrackingArea alloc] initWithRect:self.bounds
                                                     options:opts
                                                       owner:self
                                                    userInfo:nil];
    [self addTrackingArea:self.trackingArea];
}

- (void)mouseEntered:(NSEvent *)event {
    if (self.onHoverChanged) {
        self.onHoverChanged(YES);
    }
}

- (void)mouseExited:(NSEvent *)event {
    if (self.isDragging) return;
    if (self.onHoverChanged) {
        self.onHoverChanged(NO);
    }
}

- (void)mouseDown:(NSEvent *)event {
    self.isDragging = NO;
    self.dragStartScreen = [NSEvent mouseLocation];
    self.dragLastScreen = self.dragStartScreen;
}

- (void)mouseDragged:(NSEvent *)event {
    if (!self.draggable) return;
    NSPoint now = [NSEvent mouseLocation];
    CGFloat distX = now.x - self.dragStartScreen.x;
    CGFloat distY = now.y - self.dragStartScreen.y;
    if (!self.isDragging && hypot(distX, distY) >= 4.0) {
        self.isDragging = YES;
    }
    if (self.isDragging && self.onDragDelta) {
        self.onDragDelta(now.x - self.dragLastScreen.x, now.y - self.dragLastScreen.y);
        self.dragLastScreen = now;
    }
}

- (void)mouseUp:(NSEvent *)event {
    if (self.isDragging) {
        self.isDragging = NO;
        if (self.onDragEnd) {
            self.onDragEnd();
        }
        return;
    }
    if (!self.expanded && self.onCompactClick) {
        self.onCompactClick();
    }
}

@end

@interface PerchNotchPillButton : NSButton
@property(nonatomic, strong) NSColor *pillColor;
@property(nonatomic, strong) NSColor *pillHoverColor;
@property(nonatomic, assign) BOOL hovering;
@property(nonatomic, strong) NSTrackingArea *trackingArea;
@end

@implementation PerchNotchPillButton

- (instancetype)initWithFrame:(NSRect)frameRect {
    self = [super initWithFrame:frameRect];
    if (self) {
        self.bordered = NO;
        self.wantsLayer = YES;
        self.layer.cornerRadius = frameRect.size.height * 0.5;
        self.layer.masksToBounds = YES;
        self.font = [NSFont systemFontOfSize:11.5 weight:NSFontWeightMedium];
        self.bezelStyle = NSBezelStyleInline;
        [self setButtonType:NSButtonTypeMomentaryChange];
    }
    return self;
}

- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (self.trackingArea) {
        [self removeTrackingArea:self.trackingArea];
    }
    NSTrackingAreaOptions opts = NSTrackingMouseEnteredAndExited |
                                 NSTrackingActiveAlways |
                                 NSTrackingInVisibleRect;
    self.trackingArea = [[NSTrackingArea alloc] initWithRect:self.bounds
                                                     options:opts
                                                       owner:self
                                                    userInfo:nil];
    [self addTrackingArea:self.trackingArea];
}

- (void)mouseEntered:(NSEvent *)event {
    self.hovering = YES;
    [self refreshAppearance];
}

- (void)mouseExited:(NSEvent *)event {
    self.hovering = NO;
    [self refreshAppearance];
}

- (void)refreshAppearance {
    NSColor *bg = self.hovering ? (self.pillHoverColor ?: self.pillColor) : self.pillColor;
    self.layer.backgroundColor = (bg ?: [NSColor colorWithWhite:1.0 alpha:0.14]).CGColor;
}

@end

typedef struct {
    BOOL valid;
    BOOL hasNotch;
    CGFloat centerX;
    CGFloat topY;
    CGFloat notchWidth;
    CGFloat notchHeight;
    NSRect visibleFrame;
} NotchGeometry;

@interface PerchNotchController : NSObject

@property(nonatomic, assign) PerchNotchActionCallback actionCallback;
@property(nonatomic, strong) PerchNotchPanel *panel;
@property(nonatomic, strong) PerchNotchContentView *contentView;
@property(nonatomic, strong) CAShapeLayer *bgLayer;
@property(nonatomic, strong) CALayer *pulseDotLayer;
@property(nonatomic, strong) CALayer *compactMarkDot;
@property(nonatomic, strong) NSMutableArray<CALayer *> *compactBars;
@property(nonatomic, strong) NSMutableArray<CALayer *> *expandedBars;

@property(nonatomic, strong) NSTextField *modeLabel;
@property(nonatomic, strong) NSTextField *timerLabel;
@property(nonatomic, strong) NSTextField *markBadgeLabel;
@property(nonatomic, strong) NSTextField *titleLabel;
@property(nonatomic, strong) NSTextField *subtitleLabel;
@property(nonatomic, strong) PerchNotchPillButton *markButton;
@property(nonatomic, strong) PerchNotchPillButton *openButton;
@property(nonatomic, strong) PerchNotchPillButton *stopButton;
@property(nonatomic, strong) PerchNotchPillButton *sizeToggleButton;

@property(nonatomic, assign) BOOL recordingActive;
@property(nonatomic, assign) BOOL realtimeMode;
@property(nonatomic, assign) uint64_t baseElapsedSec;
@property(nonatomic, assign) CFTimeInterval elapsedSyncTime;
@property(nonatomic, assign) float targetLevel;
@property(nonatomic, assign) float smoothLevel;
@property(nonatomic, assign) uint32_t markCount;
@property(nonatomic, copy) NSString *meetingTitle;
@property(nonatomic, copy) NSString *subtitleText;

@property(nonatomic, assign) BOOL mainWindowVisible;
@property(nonatomic, assign) BOOL mainWindowMinimized;
@property(nonatomic, assign) BOOL mainWindowFocused;
@property(nonatomic, assign) BOOL expanded;
@property(nonatomic, assign) BOOL keepExpanded;
@property(nonatomic, assign) BOOL panelVisible;
@property(nonatomic, assign) double phase;

@property(nonatomic, assign) BOOL hasCustomPosition;
@property(nonatomic, assign) CGFloat customCenterX;
@property(nonatomic, assign) CGFloat customTopY;

@property(nonatomic, strong) NSTimer *animTimer;
@property(nonatomic, strong) NSTimer *collapseTimer;
@property(nonatomic, assign) NotchGeometry geometry;

@end

static PerchNotchController *gController = nil;

static NSString *FormatElapsed(uint64_t totalSeconds) {
    uint64_t hours = totalSeconds / 3600;
    uint64_t mins = (totalSeconds % 3600) / 60;
    uint64_t secs = totalSeconds % 60;
    if (hours > 0) {
        return [NSString stringWithFormat:@"%llu:%02llu:%02llu", hours, mins, secs];
    }
    return [NSString stringWithFormat:@"%02llu:%02llu", mins, secs];
}

static CGPathRef CreateNotchPath(CGSize size, CGFloat topEarRadius, CGFloat bottomRadius) {
    CGFloat w = size.width;
    CGFloat h = size.height;
    CGFloat e = MIN(topEarRadius, MIN(w * 0.1, h * 0.5));
    CGFloat r = MIN(bottomRadius, MIN((w - 2 * e) * 0.5, h * 0.5));

    CGMutablePathRef path = CGPathCreateMutable();
    CGPathMoveToPoint(path, NULL, 0, 0);
    CGPathAddQuadCurveToPoint(path, NULL, e, 0, e, e);
    CGPathAddLineToPoint(path, NULL, e, h - r);
    CGPathAddArcToPoint(path, NULL, e, h, e + r, h, r);
    CGPathAddLineToPoint(path, NULL, w - e - r, h);
    CGPathAddArcToPoint(path, NULL, w - e, h, w - e, h - r, r);
    CGPathAddLineToPoint(path, NULL, w - e, e);
    CGPathAddQuadCurveToPoint(path, NULL, w - e, 0, w, 0);
    CGPathCloseSubpath(path);
    return path;
}

@implementation PerchNotchController

- (instancetype)initWithCallback:(PerchNotchActionCallback)cb {
    self = [super init];
    if (self) {
        _actionCallback = cb;
        _mainWindowVisible = YES;
        _mainWindowMinimized = NO;
        _mainWindowFocused = YES;
        _meetingTitle = @"会议录音";
        _subtitleText = @"后台持续录音中";
        _compactBars = [NSMutableArray array];
        _expandedBars = [NSMutableArray array];
        [self buildPanel];
        [self registerNotifications];
        [self refreshGeometry];
    }
    return self;
}

- (void)dealloc {
    [self invalidateTimers];
    [[NSNotificationCenter defaultCenter] removeObserver:self];
}

- (void)registerNotifications {
    NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
    [nc addObserver:self
           selector:@selector(handleAppStateChange:)
               name:NSApplicationDidResignActiveNotification
             object:nil];
    [nc addObserver:self
           selector:@selector(handleAppStateChange:)
               name:NSApplicationDidBecomeActiveNotification
             object:nil];
    [nc addObserver:self
           selector:@selector(handleAppStateChange:)
               name:NSApplicationDidHideNotification
             object:nil];
    [nc addObserver:self
           selector:@selector(handleAppStateChange:)
               name:NSApplicationDidUnhideNotification
             object:nil];
    [nc addObserver:self
           selector:@selector(handleScreenChange:)
               name:NSApplicationDidChangeScreenParametersNotification
             object:nil];
}

- (void)handleAppStateChange:(NSNotification *)note {
    [self updateVisibilityAnimated:YES];
}

- (void)handleScreenChange:(NSNotification *)note {
    [self refreshGeometry];
    if (self.hasCustomPosition && !self.geometry.hasNotch && self.geometry.valid) {
        NSRect vf = self.geometry.visibleFrame;
        if (!NSPointInRect(NSMakePoint(self.customCenterX, self.customTopY - 12.0), vf)) {
            self.hasCustomPosition = NO;
        }
    }
    [self updateVisibilityAnimated:NO];
}

- (NotchGeometry)detectNotchGeometry {
    NotchGeometry geo = {NO, NO, 0, 0, 0, 0, NSZeroRect};
    NSArray<NSScreen *> *screens = [NSScreen screens];
    if (screens.count == 0) {
        return geo;
    }

    if (@available(macOS 12.0, *)) {
        NSScreen *notchScreen = nil;
        NSScreen *mainScreen = [NSScreen mainScreen];
        if (mainScreen && mainScreen.safeAreaInsets.top > 0.0) {
            notchScreen = mainScreen;
        } else {
            for (NSScreen *s in screens) {
                if (s.safeAreaInsets.top > 0.0) {
                    notchScreen = s;
                    break;
                }
            }
        }
        if (notchScreen) {
            CGFloat topInset = notchScreen.safeAreaInsets.top;
            NSRect frame = notchScreen.frame;
            NSRect leftArea = notchScreen.auxiliaryTopLeftArea;
            NSRect rightArea = notchScreen.auxiliaryTopRightArea;
            CGFloat notchWidth = 0;
            CGFloat centerX = NSMidX(frame);
            if (leftArea.size.width > 0 && rightArea.size.width > 0) {
                CGFloat leftEnd = NSMaxX(leftArea);
                CGFloat rightStart = NSMinX(rightArea);
                if (rightStart > leftEnd) {
                    notchWidth = rightStart - leftEnd;
                    centerX = leftEnd + notchWidth * 0.5;
                }
            }
            if (notchWidth < 120.0 || notchWidth > 320.0) {
                notchWidth = 184.0;
            }
            geo.valid = YES;
            geo.hasNotch = YES;
            geo.centerX = centerX;
            geo.topY = NSMaxY(frame);
            geo.notchWidth = ceil(notchWidth);
            geo.notchHeight = MAX(32.0, ceil(topInset));
            geo.visibleFrame = notchScreen.visibleFrame;
            return geo;
        }
    }

    // 无刘海屏（Mac mini / iMac / 外接屏）：使用菜单栏下方居中可拖拽悬浮胶囊。
    NSScreen *fallback = [NSScreen mainScreen] ?: screens.firstObject;
    if (!fallback) return geo;
    NSRect vf = fallback.visibleFrame;
    geo.valid = YES;
    geo.hasNotch = NO;
    geo.centerX = NSMidX(vf);
    geo.topY = NSMaxY(vf) - 8.0;
    geo.notchWidth = 0.0;
    geo.notchHeight = kFloatingCompactHeight;
    geo.visibleFrame = vf;
    return geo;
}

- (void)refreshGeometry {
    self.geometry = [self detectNotchGeometry];
    if (self.panelVisible && self.geometry.valid) {
        [self applyLayoutForExpanded:self.expanded animated:NO];
    }
}

- (NSTextField *)makeLabelWithFont:(NSFont *)font color:(NSColor *)color {
    NSTextField *label = [[NSTextField alloc] initWithFrame:NSZeroRect];
    label.editable = NO;
    label.selectable = NO;
    label.bordered = NO;
    label.bezeled = NO;
    label.drawsBackground = NO;
    label.font = font;
    label.textColor = color;
    label.lineBreakMode = NSLineBreakByTruncatingTail;
    label.usesSingleLineMode = YES;
    return label;
}

- (void)buildPanel {
    NSRect initial = NSMakeRect(0, 0, 156, 34);
    self.panel = [[PerchNotchPanel alloc]
        initWithContentRect:initial
                  styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
                    backing:NSBackingStoreBuffered
                      defer:NO];
    self.panel.opaque = NO;
    self.panel.backgroundColor = [NSColor clearColor];
    self.panel.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    self.panel.hasShadow = NO;
    self.panel.level = NSMainMenuWindowLevel + 3;
    self.panel.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
                                    NSWindowCollectionBehaviorFullScreenAuxiliary |
                                    NSWindowCollectionBehaviorStationary |
                                    NSWindowCollectionBehaviorIgnoresCycle;
    self.panel.hidesOnDeactivate = NO;
    self.panel.movableByWindowBackground = NO;
    self.panel.ignoresMouseEvents = NO;

    self.contentView = [[PerchNotchContentView alloc] initWithFrame:initial];
    self.contentView.wantsLayer = YES;
    self.contentView.layer.backgroundColor = [NSColor clearColor].CGColor;
    __weak typeof(self) weakSelf = self;
    self.contentView.onHoverChanged = ^(BOOL hovering) {
        [weakSelf handleHoverChanged:hovering];
    };
    self.contentView.onCompactClick = ^{
        [weakSelf emitAction:kActionOpen];
    };
    self.contentView.onDragDelta = ^(CGFloat dx, CGFloat dy) {
        [weakSelf handleDragDeltaX:dx deltaY:dy];
    };
    self.panel.contentView = self.contentView;

    self.bgLayer = [CAShapeLayer layer];
    self.bgLayer.fillColor = [NSColor blackColor].CGColor;
    self.bgLayer.lineWidth = 0.0;
    [self.contentView.layer addSublayer:self.bgLayer];

    self.pulseDotLayer = [CALayer layer];
    self.pulseDotLayer.backgroundColor = [NSColor colorWithSRGBRed:1.0 green:0.231 blue:0.188 alpha:1.0].CGColor;
    self.pulseDotLayer.cornerRadius = 3.5;
    [self.contentView.layer addSublayer:self.pulseDotLayer];

    self.compactMarkDot = [CALayer layer];
    self.compactMarkDot.backgroundColor = [NSColor colorWithSRGBRed:1.0 green:0.78 blue:0.28 alpha:1.0].CGColor;
    self.compactMarkDot.cornerRadius = 2.5;
    self.compactMarkDot.hidden = YES;
    [self.contentView.layer addSublayer:self.compactMarkDot];

    for (NSInteger i = 0; i < kCompactBarCount; i++) {
        CALayer *bar = [CALayer layer];
        bar.backgroundColor = [NSColor colorWithSRGBRed:1.0 green:0.27 blue:0.23 alpha:0.95].CGColor;
        bar.cornerRadius = 1.2;
        [self.contentView.layer addSublayer:bar];
        [self.compactBars addObject:bar];
    }

    for (NSInteger i = 0; i < kExpandedBarCount; i++) {
        CALayer *bar = [CALayer layer];
        bar.backgroundColor = [NSColor colorWithSRGBRed:1.0 green:0.35 blue:0.25 alpha:0.92].CGColor;
        bar.cornerRadius = 1.5;
        bar.hidden = YES;
        [self.contentView.layer addSublayer:bar];
        [self.expandedBars addObject:bar];
    }

    self.modeLabel = [self makeLabelWithFont:[NSFont systemFontOfSize:11.5 weight:NSFontWeightSemibold]
                                       color:[NSColor colorWithWhite:1.0 alpha:0.92]];
    self.modeLabel.stringValue = @"实时转录";
    self.modeLabel.hidden = YES;
    [self.contentView addSubview:self.modeLabel];

    self.timerLabel = [self makeLabelWithFont:[NSFont monospacedDigitSystemFontOfSize:11.5 weight:NSFontWeightMedium]
                                        color:[NSColor colorWithWhite:1.0 alpha:0.94]];
    self.timerLabel.alignment = NSTextAlignmentRight;
    self.timerLabel.stringValue = @"00:00";
    [self.contentView addSubview:self.timerLabel];

    self.markBadgeLabel = [self makeLabelWithFont:[NSFont systemFontOfSize:10.5 weight:NSFontWeightSemibold]
                                            color:[NSColor colorWithSRGBRed:1.0 green:0.78 blue:0.28 alpha:1.0]];
    self.markBadgeLabel.alignment = NSTextAlignmentRight;
    self.markBadgeLabel.hidden = YES;
    [self.contentView addSubview:self.markBadgeLabel];

    self.titleLabel = [self makeLabelWithFont:[NSFont systemFontOfSize:13 weight:NSFontWeightSemibold]
                                        color:[NSColor whiteColor]];
    self.titleLabel.hidden = YES;
    [self.contentView addSubview:self.titleLabel];

    self.subtitleLabel = [self makeLabelWithFont:[NSFont systemFontOfSize:11.5 weight:NSFontWeightRegular]
                                           color:[NSColor colorWithWhite:1.0 alpha:0.72]];
    self.subtitleLabel.lineBreakMode = NSLineBreakByTruncatingHead;
    self.subtitleLabel.hidden = YES;
    [self.contentView addSubview:self.subtitleLabel];

    self.markButton = [self makePillButtonWithTitle:@"重点"
                                             bgColor:[NSColor colorWithSRGBRed:0.96 green:0.65 blue:0.14 alpha:0.24]
                                          hoverColor:[NSColor colorWithSRGBRed:0.96 green:0.65 blue:0.14 alpha:0.4]
                                           textColor:[NSColor colorWithSRGBRed:1.0 green:0.84 blue:0.42 alpha:1.0]
                                              action:@selector(onMarkPressed:)];
    self.markButton.hidden = YES;
    [self.contentView addSubview:self.markButton];

    self.openButton = [self makePillButtonWithTitle:@"打开窗口"
                                             bgColor:[NSColor colorWithWhite:1.0 alpha:0.14]
                                          hoverColor:[NSColor colorWithWhite:1.0 alpha:0.24]
                                           textColor:[NSColor whiteColor]
                                              action:@selector(onOpenPressed:)];
    self.openButton.hidden = YES;
    [self.contentView addSubview:self.openButton];

    self.stopButton = [self makePillButtonWithTitle:@"结束录音"
                                             bgColor:[NSColor colorWithSRGBRed:1.0 green:0.23 blue:0.19 alpha:0.28]
                                          hoverColor:[NSColor colorWithSRGBRed:1.0 green:0.23 blue:0.19 alpha:0.46]
                                           textColor:[NSColor colorWithSRGBRed:1.0 green:0.68 blue:0.65 alpha:1.0]
                                              action:@selector(onStopPressed:)];
    self.stopButton.hidden = YES;
    [self.contentView addSubview:self.stopButton];

    self.sizeToggleButton = [[PerchNotchPillButton alloc] initWithFrame:NSMakeRect(0, 0, 22, 22)];
    self.sizeToggleButton.title = @"";
    self.sizeToggleButton.imagePosition = NSImageOnly;
    self.sizeToggleButton.imageScaling = NSImageScaleProportionallyDown;
    self.sizeToggleButton.target = self;
    self.sizeToggleButton.action = @selector(onSizeTogglePressed:);
    self.sizeToggleButton.hidden = YES;
    [self updateSizeToggleButtonAppearance];
    [self.contentView addSubview:self.sizeToggleButton];
}

- (PerchNotchPillButton *)makePillButtonWithTitle:(NSString *)title
                                          bgColor:(NSColor *)bgColor
                                       hoverColor:(NSColor *)hoverColor
                                        textColor:(NSColor *)textColor
                                           action:(SEL)action {
    PerchNotchPillButton *btn = [[PerchNotchPillButton alloc] initWithFrame:NSMakeRect(0, 0, 88, 28)];
    btn.title = title;
    btn.pillColor = bgColor;
    btn.pillHoverColor = hoverColor;
    btn.target = self;
    btn.action = action;
    NSAttributedString *attr = [[NSAttributedString alloc]
        initWithString:title
            attributes:@{
                NSForegroundColorAttributeName : textColor,
                NSFontAttributeName : [NSFont systemFontOfSize:11.5 weight:NSFontWeightMedium],
            }];
    btn.attributedTitle = attr;
    [btn refreshAppearance];
    return btn;
}

- (void)onMarkPressed:(id)sender {
    [self emitAction:kActionMark];
}

- (void)onOpenPressed:(id)sender {
    [self emitAction:kActionOpen];
}

- (void)updateSizeToggleButtonAppearance {
    if (!self.sizeToggleButton) return;
    BOOL locked = self.keepExpanded;
    NSColor *tintColor = nil;
    if (locked) {
        tintColor = [NSColor colorWithSRGBRed:1.0 green:0.84 blue:0.42 alpha:1.0];
        self.sizeToggleButton.pillColor = [NSColor colorWithSRGBRed:0.96 green:0.65 blue:0.14 alpha:0.34];
        self.sizeToggleButton.pillHoverColor = [NSColor colorWithSRGBRed:0.96 green:0.65 blue:0.14 alpha:0.50];
        self.sizeToggleButton.contentTintColor = tintColor;
        self.sizeToggleButton.toolTip = @"缩小为迷你框";
    } else {
        tintColor = [NSColor colorWithWhite:1.0 alpha:0.92];
        self.sizeToggleButton.pillColor = [NSColor colorWithWhite:1.0 alpha:0.16];
        self.sizeToggleButton.pillHoverColor = [NSColor colorWithWhite:1.0 alpha:0.28];
        self.sizeToggleButton.contentTintColor = tintColor;
        self.sizeToggleButton.toolTip = @"保持大框（不自动缩小）";
    }

    NSImage *symbolImage = nil;
    if (@available(macOS 11.0, *)) {
        NSString *symbolName = locked ? @"arrow.down.right.and.arrow.up.left" : @"arrow.up.left.and.arrow.down.right";
        NSString *desc = locked ? @"缩小为迷你框" : @"保持大框（不自动缩小）";
        NSImage *base = [NSImage imageWithSystemSymbolName:symbolName accessibilityDescription:desc];
        if (base) {
            NSImageSymbolConfiguration *cfg = [NSImageSymbolConfiguration
                configurationWithPointSize:11.0
                                    weight:NSFontWeightSemibold];
            if (@available(macOS 12.0, *)) {
                NSImageSymbolConfiguration *colorCfg = [NSImageSymbolConfiguration
                    configurationWithPaletteColors:@[ tintColor ]];
                cfg = [cfg configurationByApplyingConfiguration:colorCfg];
                symbolImage = [base imageWithSymbolConfiguration:cfg] ?: base;
                [symbolImage setTemplate:NO];
            } else {
                symbolImage = [base imageWithSymbolConfiguration:cfg] ?: base;
                [symbolImage setTemplate:YES];
            }
        }
    }

    if (symbolImage) {
        self.sizeToggleButton.image = symbolImage;
        self.sizeToggleButton.imagePosition = NSImageOnly;
        self.sizeToggleButton.title = @"";
    } else {
        self.sizeToggleButton.image = nil;
        self.sizeToggleButton.imagePosition = NSNoImage;
        self.sizeToggleButton.attributedTitle = [[NSAttributedString alloc]
            initWithString:(locked ? @"↘" : @"↗")
                attributes:@{
                    NSForegroundColorAttributeName : tintColor,
                    NSFontAttributeName : [NSFont systemFontOfSize:11.0 weight:NSFontWeightSemibold],
                }];
    }
    [self.sizeToggleButton refreshAppearance];
}

- (void)onSizeTogglePressed:(id)sender {
    [self.collapseTimer invalidate];
    self.collapseTimer = nil;
    self.keepExpanded = !self.keepExpanded;
    [self updateSizeToggleButtonAppearance];
    if (self.keepExpanded) {
        self.expanded = YES;
        self.contentView.expanded = YES;
    } else {
        self.sizeToggleButton.hovering = NO;
        [self.sizeToggleButton refreshAppearance];
        self.expanded = NO;
        self.contentView.expanded = NO;
        [self applyLayoutForExpanded:NO animated:YES];
    }
}

- (void)onStopPressed:(id)sender {
    [self emitAction:kActionStop];
}

- (void)emitAction:(int32_t)action {
    if (self.actionCallback) {
        self.actionCallback(action);
    }
}

- (void)handleDragDeltaX:(CGFloat)dx deltaY:(CGFloat)dy {
    if (self.geometry.hasNotch || !self.geometry.valid) return;
    NSRect cur = self.panel.frame;
    CGFloat w = cur.size.width;
    CGFloat h = cur.size.height;
    NSRect vf = self.geometry.visibleFrame;
    CGFloat nextX = cur.origin.x + dx;
    CGFloat nextY = cur.origin.y + dy;
    nextX = MAX(NSMinX(vf) + 4.0, MIN(NSMaxX(vf) - w - 4.0, nextX));
    nextY = MAX(NSMinY(vf) + 4.0, MIN(NSMaxY(vf) - h - 4.0, nextY));
    [self.panel setFrameOrigin:NSMakePoint(round(nextX), round(nextY))];
    self.hasCustomPosition = YES;
    self.customCenterX = nextX + w * 0.5;
    self.customTopY = nextY + h;
}

- (void)handleHoverChanged:(BOOL)hovering {
    if (!self.panelVisible) return;
    [self.collapseTimer invalidate];
    self.collapseTimer = nil;
    if (hovering) {
        if (!self.expanded) {
            self.expanded = YES;
            self.contentView.expanded = YES;
            [self applyLayoutForExpanded:YES animated:YES];
        }
    } else {
        if (self.keepExpanded) return;
        __weak typeof(self) weakSelf = self;
        self.collapseTimer = [NSTimer scheduledTimerWithTimeInterval:0.18
                                                             repeats:NO
                                                               block:^(NSTimer *timer) {
            if (!weakSelf || weakSelf.keepExpanded) return;
            weakSelf.expanded = NO;
            weakSelf.contentView.expanded = NO;
            [weakSelf applyLayoutForExpanded:NO animated:YES];
        }];
    }
}

- (uint64_t)currentElapsedSeconds {
    if (!self.recordingActive) return self.baseElapsedSec;
    CFTimeInterval delta = MAX(0, CACurrentMediaTime() - self.elapsedSyncTime);
    return self.baseElapsedSec + (uint64_t)floor(delta);
}

- (void)applyLayoutForExpanded:(BOOL)exp animated:(BOOL)animated {
    if (!self.geometry.valid) return;
    BOOL isNotch = self.geometry.hasNotch;
    self.contentView.draggable = !isNotch;
    self.panel.hasShadow = !isNotch;
    self.panel.level = isNotch ? (NSMainMenuWindowLevel + 3) : NSStatusWindowLevel;

    CGFloat w, h, x, y, padX, headerH;
    CGPathRef path;

    if (isNotch) {
        CGFloat ear = 10.0;
        CGFloat notchW = self.geometry.notchWidth;
        CGFloat notchH = self.geometry.notchHeight;
        w = exp ? MAX(notchW + 224.0, kExpandedMinWidth) : (notchW + kCompactWingPadding * 2.0);
        h = exp ? (notchH + kExpandedBodyHeight) : (notchH + 2.0);
        x = round(self.geometry.centerX - w * 0.5);
        y = round(self.geometry.topY - h);
        padX = ear + 16.0;
        headerH = notchH;
        path = CreateNotchPath(CGSizeMake(w, h), ear, exp ? 20.0 : 12.0);
        self.bgLayer.lineWidth = 0.0;
        self.bgLayer.strokeColor = NULL;
    } else {
        w = exp ? kFloatingExpandedWidth : kFloatingCompactWidth;
        h = exp ? kFloatingExpandedHeight : kFloatingCompactHeight;
        CGFloat anchorCX = self.hasCustomPosition ? self.customCenterX : self.geometry.centerX;
        CGFloat anchorTop = self.hasCustomPosition ? self.customTopY : self.geometry.topY;
        NSRect vf = self.geometry.visibleFrame;
        x = MAX(NSMinX(vf) + 6.0, MIN(NSMaxX(vf) - w - 6.0, round(anchorCX - w * 0.5)));
        y = MAX(NSMinY(vf) + 6.0, MIN(NSMaxY(vf) - h - 4.0, round(anchorTop - h)));
        padX = 16.0;
        headerH = 30.0;
        CGFloat radius = exp ? 22.0 : (h * 0.5);
        path = CGPathCreateWithRoundedRect(CGRectMake(0.5, 0.5, w - 1.0, h - 1.0), radius, radius, NULL);
        self.bgLayer.lineWidth = 1.0;
        self.bgLayer.strokeColor = [NSColor colorWithWhite:1.0 alpha:0.15].CGColor;
    }

    NSRect targetFrame = NSMakeRect(x, y, w, h);
    if (animated) {
        [NSAnimationContext runAnimationGroup:^(NSAnimationContext *ctx) {
            ctx.duration = 0.22;
            ctx.timingFunction = [CAMediaTimingFunction functionWithName:kCAMediaTimingFunctionEaseInEaseOut];
            [self.panel.animator setFrame:targetFrame display:YES];
        }];
    } else {
        [self.panel setFrame:targetFrame display:YES];
    }

    self.contentView.frame = NSMakeRect(0, 0, w, h);
    [CATransaction begin];
    if (animated) {
        [CATransaction setAnimationDuration:0.22];
        [CATransaction setAnimationTimingFunction:[CAMediaTimingFunction functionWithName:kCAMediaTimingFunctionEaseInEaseOut]];
    } else {
        [CATransaction setDisableActions:YES];
    }
    self.bgLayer.frame = CGRectMake(0, 0, w, h);
    self.bgLayer.path = path;
    CGPathRelease(path);

    CGFloat headerMidY = isNotch ? (headerH * 0.5) : (exp ? 19.0 : (h * 0.5));
    CGFloat wingTop = headerMidY - 8.5;

    if (!exp) {
        CGFloat dotX = isNotch ? 23.0 : 14.0;
        self.pulseDotLayer.frame = CGRectMake(dotX, headerMidY - 3.5, 7.0, 7.0);
        self.timerLabel.frame = NSMakeRect(w - (isNotch ? 66.0 : 60.0), wingTop - 1.0, 46.0, 18.0);
        self.timerLabel.font = [NSFont monospacedDigitSystemFontOfSize:11.0 weight:NSFontWeightMedium];
        if (!isNotch && self.markCount > 0) {
            self.compactMarkDot.frame = CGRectMake(w - 64.0, headerMidY - 2.5, 5.0, 5.0);
            self.compactMarkDot.hidden = NO;
        } else {
            self.compactMarkDot.hidden = YES;
        }
        for (NSInteger i = 0; i < (NSInteger)self.compactBars.count; i++) {
            self.compactBars[i].hidden = NO;
        }
        for (CALayer *bar in self.expandedBars) {
            bar.hidden = YES;
        }
        self.modeLabel.hidden = YES;
        self.markBadgeLabel.hidden = YES;
        self.titleLabel.hidden = YES;
        self.subtitleLabel.hidden = YES;
        self.markButton.hidden = YES;
        self.openButton.hidden = YES;
        self.stopButton.hidden = YES;
        self.sizeToggleButton.hovering = NO;
        [self.sizeToggleButton refreshAppearance];
        self.sizeToggleButton.hidden = YES;
    } else {
        self.compactMarkDot.hidden = YES;
        self.pulseDotLayer.frame = CGRectMake(padX, headerMidY - 3.5, 7.0, 7.0);
        self.modeLabel.frame = NSMakeRect(padX + 12.0, wingTop - 1.0, 84.0, 18.0);
        self.modeLabel.stringValue = self.realtimeMode ? @"实时转录" : @"会议录音";
        self.modeLabel.hidden = NO;

        self.sizeToggleButton.frame = NSMakeRect(w - padX - 22.0, headerMidY - 11.0, 22.0, 22.0);
        self.sizeToggleButton.layer.cornerRadius = 11.0;
        self.sizeToggleButton.hidden = NO;
        [self updateSizeToggleButtonAppearance];

        self.timerLabel.frame = NSMakeRect(w - padX - 22.0 - 6.0 - 52.0, wingTop - 1.0, 52.0, 18.0);
        self.timerLabel.font = [NSFont monospacedDigitSystemFontOfSize:11.5 weight:NSFontWeightSemibold];

        CGFloat bodyY = isNotch ? (headerH + 8.0) : 38.0;
        CGFloat innerW = w - 2.0 * padX;

        if (self.markCount > 0) {
            self.markBadgeLabel.stringValue = [NSString stringWithFormat:@"重点 %u", self.markCount];
            if (isNotch) {
                self.markBadgeLabel.frame = NSMakeRect(padX + innerW - 68.0 - 58.0, bodyY + 2.0, 54.0, 16.0);
            } else {
                self.markBadgeLabel.frame = NSMakeRect(w - padX - 22.0 - 6.0 - 52.0 - 6.0 - 54.0, wingTop, 54.0, 16.0);
            }
            self.markBadgeLabel.hidden = NO;
        } else {
            self.markBadgeLabel.hidden = YES;
        }

        for (CALayer *bar in self.compactBars) {
            bar.hidden = YES;
        }
        for (CALayer *bar in self.expandedBars) {
            bar.hidden = NO;
        }

        CGFloat titleReserve = (isNotch && self.markCount > 0) ? (76.0 + 58.0) : 76.0;
        self.titleLabel.frame = NSMakeRect(padX, bodyY, MAX(60.0, innerW - titleReserve), 19.0);
        self.titleLabel.stringValue = self.meetingTitle.length ? self.meetingTitle : @"会议录音";
        self.titleLabel.hidden = NO;

        self.subtitleLabel.frame = NSMakeRect(padX, bodyY + 23.0, innerW, 18.0);
        self.subtitleLabel.stringValue = self.subtitleText.length ? self.subtitleText : @"后台持续录音中";
        self.subtitleLabel.hidden = NO;

        CGFloat btnY = bodyY + 54.0;
        CGFloat gap = 8.0;
        CGFloat btnW = floor((innerW - gap * 2.0) / 3.0);
        self.markButton.frame = NSMakeRect(padX, btnY, btnW, 28.0);
        self.openButton.frame = NSMakeRect(padX + btnW + gap, btnY, btnW, 28.0);
        self.stopButton.frame = NSMakeRect(padX + (btnW + gap) * 2.0, btnY, btnW, 28.0);
        self.markButton.hidden = NO;
        self.openButton.hidden = NO;
        self.stopButton.hidden = NO;
    }
    [CATransaction commit];
    [self updateAnimationFrame];
}

- (void)updateAnimationFrame {
    self.phase += 0.22;
    self.smoothLevel = self.smoothLevel * 0.72f + self.targetLevel * 0.28f;
    self.targetLevel *= 0.92f;
    float lvl = MAX(0.08f, MIN(1.0f, self.smoothLevel));

    self.timerLabel.stringValue = FormatElapsed([self currentElapsedSeconds]);

    float dotAlpha = 0.55f + 0.45f * (float)sin(self.phase * 0.75);
    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    self.pulseDotLayer.opacity = dotAlpha;

    BOOL isNotch = self.geometry.hasNotch;
    if (!self.expanded) {
        CGFloat baseX = isNotch ? 36.0 : 28.0;
        CGFloat midY = isNotch ? (self.geometry.notchHeight * 0.5) : (kFloatingCompactHeight * 0.5);
        for (NSInteger i = 0; i < (NSInteger)self.compactBars.count; i++) {
            double wave = 0.42 + 0.58 * fabs(sin(self.phase * 1.1 + i * 0.85));
            CGFloat bh = MAX(4.0, MIN(15.0, (CGFloat)(3.5 + 11.5 * lvl * wave)));
            self.compactBars[i].frame = CGRectMake(baseX + i * 4.5, midY - bh * 0.5, 2.5, bh);
        }
    } else {
        CGFloat padX = isNotch ? 26.0 : 16.0;
        CGFloat innerW = self.contentView.bounds.size.width - 2.0 * padX;
        CGFloat barAreaW = 68.0;
        CGFloat startX = padX + innerW - barAreaW;
        CGFloat bodyY = isNotch ? (self.geometry.notchHeight + 8.0) : 38.0;
        CGFloat midY = bodyY + 9.5;
        CGFloat step = barAreaW / kExpandedBarCount;
        for (NSInteger i = 0; i < (NSInteger)self.expandedBars.count; i++) {
            double wave = 0.35 + 0.65 * fabs(sin(self.phase * 1.25 + i * 0.62));
            CGFloat bh = MAX(3.5, MIN(18.0, (CGFloat)(3.0 + 15.0 * lvl * wave)));
            self.expandedBars[i].frame = CGRectMake(startX + i * step, midY - bh * 0.5, 3.0, bh);
        }
    }
    [CATransaction commit];
}

- (void)startAnimTimer {
    if (self.animTimer) return;
    __weak typeof(self) weakSelf = self;
    self.animTimer = [NSTimer scheduledTimerWithTimeInterval:1.0 / 30.0
                                                     repeats:YES
                                                       block:^(NSTimer *timer) {
        [weakSelf updateAnimationFrame];
    }];
    [[NSRunLoop mainRunLoop] addTimer:self.animTimer forMode:NSRunLoopCommonModes];
}

- (void)invalidateTimers {
    [self.animTimer invalidate];
    self.animTimer = nil;
    [self.collapseTimer invalidate];
    self.collapseTimer = nil;
}

- (BOOL)shouldBeVisible {
    if (!self.recordingActive || !self.geometry.valid) {
        return NO;
    }
    BOOL appActive = [NSApp isActive];
    return !appActive || !self.mainWindowVisible || self.mainWindowMinimized;
}

- (void)updateVisibilityAnimated:(BOOL)animated {
    BOOL show = [self shouldBeVisible];
    if (show) {
        if (!self.panelVisible) {
            BOOL startExpanded = self.keepExpanded;
            self.panelVisible = YES;
            self.expanded = startExpanded;
            self.contentView.expanded = startExpanded;
            [self applyLayoutForExpanded:startExpanded animated:NO];
            self.panel.alphaValue = 0.0;
            [self.panel orderFrontRegardless];
            if (animated) {
                [NSAnimationContext runAnimationGroup:^(NSAnimationContext *ctx) {
                    ctx.duration = 0.18;
                    self.panel.animator.alphaValue = 1.0;
                }];
            } else {
                self.panel.alphaValue = 1.0;
            }
            [self startAnimTimer];
        } else {
            [self applyLayoutForExpanded:self.expanded animated:NO];
        }
    } else if (self.panelVisible) {
        self.panelVisible = NO;
        self.expanded = NO;
        self.contentView.expanded = NO;
        [self invalidateTimers];
        [self.panel orderOut:nil];
    }
}

- (void)updateStateWithActive:(BOOL)active
                   elapsedSec:(uint64_t)elapsedSec
                        level:(float)level
                    markCount:(uint32_t)markCount
                 realtimeMode:(BOOL)realtimeMode
                        title:(NSString *)title
                     subtitle:(NSString *)subtitle {
    self.recordingActive = active;
    if (!active) {
        self.keepExpanded = NO;
        [self updateSizeToggleButtonAppearance];
    }
    self.realtimeMode = realtimeMode;
    self.baseElapsedSec = elapsedSec;
    self.elapsedSyncTime = CACurrentMediaTime();
    if (level > self.targetLevel) {
        self.targetLevel = MAX(0.0f, MIN(1.0f, level));
    }
    BOOL hadMark = (self.markCount > 0);
    self.markCount = markCount;
    self.meetingTitle = title ?: @"会议录音";
    self.subtitleText = subtitle ?: @"后台持续录音中";

    if (self.expanded && self.panelVisible) {
        self.modeLabel.stringValue = self.realtimeMode ? @"实时转录" : @"会议录音";
        self.titleLabel.stringValue = self.meetingTitle;
        self.subtitleLabel.stringValue = self.subtitleText;
        BOOL hasMark = (self.markCount > 0);
        if (hasMark) {
            self.markBadgeLabel.stringValue = [NSString stringWithFormat:@"重点 %u", self.markCount];
            self.markBadgeLabel.hidden = NO;
        } else {
            self.markBadgeLabel.hidden = YES;
        }
        if (self.geometry.hasNotch && hadMark != hasMark) {
            [self applyLayoutForExpanded:YES animated:NO];
        }
    }
    [self updateVisibilityAnimated:YES];
}

- (void)shutdown {
    [self invalidateTimers];
    self.recordingActive = NO;
    self.keepExpanded = NO;
    self.panelVisible = NO;
    [self updateSizeToggleButtonAppearance];
    [self.panel orderOut:nil];
}

@end

void perch_notch_init(PerchNotchActionCallback action_cb) {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (!gController) {
            gController = [[PerchNotchController alloc] initWithCallback:action_cb];
        } else {
            gController.actionCallback = action_cb;
        }
    });
}

void perch_notch_update(bool active,
                        uint64_t elapsed_sec,
                        float level,
                        uint32_t mark_count,
                        bool realtime_mode,
                        const char *title,
                        const char *subtitle) {
    NSString *titleStr = title ? [NSString stringWithUTF8String:title] : @"会议录音";
    NSString *subStr = subtitle ? [NSString stringWithUTF8String:subtitle] : @"后台持续录音中";
    dispatch_async(dispatch_get_main_queue(), ^{
        if (!gController) return;
        [gController updateStateWithActive:(BOOL)active
                                elapsedSec:elapsed_sec
                                     level:level
                                 markCount:mark_count
                              realtimeMode:(BOOL)realtime_mode
                                     title:titleStr
                                  subtitle:subStr];
    });
}

void perch_notch_set_window_state(bool visible, bool minimized, bool focused) {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (!gController) return;
        gController.mainWindowVisible = (BOOL)visible;
        gController.mainWindowMinimized = (BOOL)minimized;
        gController.mainWindowFocused = (BOOL)focused;
        [gController updateVisibilityAnimated:YES];
    });
}

void perch_notch_shutdown(void) {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (gController) {
            [gController shutdown];
        }
    });
}
