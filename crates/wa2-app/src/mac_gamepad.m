// Native macOS GameController bridge: polls the active gamepad once per frame. DualSense,
// DualShock 4, Xbox, MFi, Switch Pro Controller and a combined Joy-Con pair use the extended
// profile; a single sideways Joy-Con falls back to the micro profile.
//
// The extended profile reports face buttons by physical position (A = bottom, B = right,
// X = left, Y = top; see GCExtendedGamepad.h), never by printed label. So PlayStation
// Cross/Circle/Square/Triangle and Nintendo B/A/Y/X both arrive as south/east/west/north, and the
// east button (○ / Nintendo A) is "confirm", as on Japanese consoles.
#import <Foundation/Foundation.h>
#import <GameController/GameController.h>
#include <stdint.h>
#include <string.h>

typedef struct {
    uint32_t buttons;
    float lx;
    float ly;
    int32_t connected;
} Wa2PadState;

enum {
    WA2_PAD_SOUTH = 1u << 0,
    WA2_PAD_EAST = 1u << 1,
    WA2_PAD_WEST = 1u << 2,
    WA2_PAD_NORTH = 1u << 3,
    WA2_PAD_L1 = 1u << 4,
    WA2_PAD_R1 = 1u << 5,
    WA2_PAD_L2 = 1u << 6,
    WA2_PAD_R2 = 1u << 7,
    WA2_PAD_UP = 1u << 8,
    WA2_PAD_DOWN = 1u << 9,
    WA2_PAD_LEFT = 1u << 10,
    WA2_PAD_RIGHT = 1u << 11,
    WA2_PAD_START = 1u << 12,
    WA2_PAD_SELECT = 1u << 13,
    WA2_PAD_L3 = 1u << 14,
    WA2_PAD_R3 = 1u << 15,
};

static GCExtendedGamepad *wa2_active_gamepad(void) {
    GCController *cur = GCController.current;
    if (cur.extendedGamepad != nil) {
        return cur.extendedGamepad;
    }
    for (GCController *c in GCController.controllers) {
        if (c.extendedGamepad != nil) {
            return c.extendedGamepad;
        }
    }
    return nil;
}

static GCMicroGamepad *wa2_active_micro_gamepad(void) {
    GCController *cur = GCController.current;
    if (cur.microGamepad != nil) {
        return cur.microGamepad;
    }
    for (GCController *c in GCController.controllers) {
        if (c.microGamepad != nil) {
            return c.microGamepad;
        }
    }
    return nil;
}

void wa2_pad_poll(Wa2PadState *out) {
    @autoreleasepool {
        memset(out, 0, sizeof(*out));
        GCExtendedGamepad *g = wa2_active_gamepad();
        if (g == nil) {
            // Single Joy-Con (sideways): D-pad + two face buttons + menu.
            GCMicroGamepad *m = wa2_active_micro_gamepad();
            if (m == nil) {
                return;
            }
            out->connected = 1;
            uint32_t b = 0;
            if (m.buttonA.isPressed) b |= WA2_PAD_EAST;   // primary: confirm / advance
            if (m.buttonX.isPressed) b |= WA2_PAD_SOUTH;  // secondary: hide window / back
            if (m.buttonMenu.isPressed) b |= WA2_PAD_NORTH; // system menu
            if (m.dpad.up.isPressed) b |= WA2_PAD_UP;
            if (m.dpad.down.isPressed) b |= WA2_PAD_DOWN;
            if (m.dpad.left.isPressed) b |= WA2_PAD_LEFT;
            if (m.dpad.right.isPressed) b |= WA2_PAD_RIGHT;
            out->buttons = b;
            return;
        }
        out->connected = 1;
        uint32_t b = 0;
        if (g.buttonA.isPressed) b |= WA2_PAD_SOUTH;
        if (g.buttonB.isPressed) b |= WA2_PAD_EAST;
        if (g.buttonX.isPressed) b |= WA2_PAD_WEST;
        if (g.buttonY.isPressed) b |= WA2_PAD_NORTH;
        if (g.leftShoulder.isPressed) b |= WA2_PAD_L1;
        if (g.rightShoulder.isPressed) b |= WA2_PAD_R1;
        if (g.leftTrigger.isPressed) b |= WA2_PAD_L2;
        if (g.rightTrigger.isPressed) b |= WA2_PAD_R2;
        if (g.dpad.up.isPressed) b |= WA2_PAD_UP;
        if (g.dpad.down.isPressed) b |= WA2_PAD_DOWN;
        if (g.dpad.left.isPressed) b |= WA2_PAD_LEFT;
        if (g.dpad.right.isPressed) b |= WA2_PAD_RIGHT;
        // DualSense: buttonMenu = OPTIONS (the PS3 START position), buttonOptions = CREATE (SELECT).
        if (g.buttonMenu.isPressed) b |= WA2_PAD_START;
        if (g.buttonOptions != nil && g.buttonOptions.isPressed) b |= WA2_PAD_SELECT;
        if (g.leftThumbstickButton != nil && g.leftThumbstickButton.isPressed) b |= WA2_PAD_L3;
        if (g.rightThumbstickButton != nil && g.rightThumbstickButton.isPressed) b |= WA2_PAD_R3;
        out->buttons = b;
        out->lx = g.leftThumbstick.xAxis.value;
        out->ly = g.leftThumbstick.yAxis.value;
    }
}
