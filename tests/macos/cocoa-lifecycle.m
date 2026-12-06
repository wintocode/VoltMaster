// Build and run against the release bundle using the command in docs/validation/m1-routing.md.
#import <Cocoa/Cocoa.h>
#include <assert.h>
#include <dlfcn.h>
#include <pthread.h>
#include <stdatomic.h>
#include <unistd.h>
#include <clap/clap.h>

static const void *extension(const clap_host_t *host, const char *id) { return NULL; }
static void ignore(const clap_host_t *host) {}
static const clap_host_t host = {
    CLAP_VERSION_INIT, NULL, "VoltMaster Cocoa Check", "VoltMaster", "", "1",
    extension, ignore, ignore, ignore
};

typedef struct {
    const clap_plugin_t *plugin;
    pthread_t thread;
    atomic_bool stop;
    atomic_uint blocks;
    float expected;
} running_probe;

static uint32_t event_count(const clap_input_events_t *events) { return 1; }
static const clap_event_header_t *event_at(const clap_input_events_t *events, uint32_t index) {
    return index == 0 ? events->ctx : NULL;
}
static bool discard_event(const clap_output_events_t *events, const clap_event_header_t *event) { return true; }

static void *render(void *context) {
    running_probe *probe = context;
    float input[8] = {0, 0, -0.75f}, output[8] = {0};
    float *inChannel = input, *outChannel = output;
    clap_audio_buffer_t in = {.data32 = &inChannel, .channel_count = 1};
    clap_audio_buffer_t out = {.data32 = &outChannel, .channel_count = 1};
    clap_event_midi_t note = {
        .header = {.size = sizeof(note), .time = 0, .space_id = CLAP_CORE_EVENT_SPACE_ID, .type = CLAP_EVENT_MIDI},
        .port_index = 0, .data = {0x90, 72, 100}
    };
    clap_input_events_t events = {.ctx = &note, .size = event_count, .get = event_at};
    clap_output_events_t discard = {.try_push = discard_event};
    clap_process_t block = {.steady_time = 0, .frames_count = 8, .audio_inputs_count = 1, .audio_inputs = &in,
                            .audio_outputs_count = 1, .audio_outputs = &out, .in_events = &events, .out_events = &discard};
    assert(probe->plugin->start_processing(probe->plugin));
    while (!atomic_load(&probe->stop)) {
        assert(probe->plugin->process(probe->plugin, &block) == CLAP_PROCESS_CONTINUE);
        for (size_t i = 0; i < 8; ++i) assert(output[i] == probe->expected);
        atomic_fetch_add(&probe->blocks, 1);
        block.steady_time += 8;
        usleep(2000);
    }
    probe->plugin->stop_processing(probe->plugin);
    return NULL;
}

static void start(running_probe *probe) {
    assert(probe->plugin->init(probe->plugin));
    assert(probe->plugin->activate(probe->plugin, 48000, 8, 8));
    assert(pthread_create(&probe->thread, NULL, render, probe) == 0);
}
static void finish(running_probe *probe) {
    atomic_store(&probe->stop, true);
    pthread_join(probe->thread, NULL);
    assert(atomic_load(&probe->blocks) > 0);
    probe->plugin->deactivate(probe->plugin);
    probe->plugin->destroy(probe->plugin);
}

static void pump(void) {
    [[NSRunLoop currentRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.12]];
}

static NSView *attach(const clap_plugin_t *plugin, NSView *view) {
    const clap_plugin_gui_t *gui = plugin->get_extension(plugin, CLAP_EXT_GUI);
    assert(gui && gui->create(plugin, CLAP_WINDOW_API_COCOA, false));
    uint32_t width, height;
    assert(gui->get_size(plugin, &width, &height) && width > 0 && height > 0);
    const NSSize size = NSMakeSize(width, height);
    [view.window setContentSize:size];
    const clap_window_t parent = {.api = CLAP_WINDOW_API_COCOA, .cocoa = (__bridge void *)view};
    const NSUInteger initial = view.subviews.count;
    assert(gui->set_parent(plugin, &parent));
    assert(view.subviews.count == initial + 1);
    NSView *child = view.subviews.lastObject;
    assert(NSEqualSizes(child.frame.size, size));
    assert(child.isHidden);
    assert(gui->show(plugin));
    pump();
    assert(!child.isHidden);
    return child;
}

static void dismiss(const clap_plugin_t *plugin, NSView *child) {
    const clap_plugin_gui_t *gui = plugin->get_extension(plugin, CLAP_EXT_GUI);
    assert(gui->hide(plugin));
    assert(child.isHidden);
    assert(gui->show(plugin));
    pump();
    assert(!child.isHidden);
    gui->destroy(plugin);
    pump();
    assert(child.superview == nil);
}

int main(int argc, char **argv) {
    if (argc != 2) return 2;
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp finishLaunching];
        NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 360, 200)
            styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:NO];
        window.releasedWhenClosed = NO;
        window.title = @"VoltMaster editor check";
        [window orderFront:nil];
        NSBundle *bundle = [NSBundle bundleWithPath:[NSString stringWithUTF8String:argv[1]]];
        assert(bundle);
        void *library = dlopen(bundle.executablePath.fileSystemRepresentation, RTLD_NOW | RTLD_LOCAL);
        assert(library);
        const clap_plugin_entry_t *entry = dlsym(library, "clap_entry");
        assert(entry && entry->init(argv[1]));
        const clap_plugin_factory_t *factory = entry->get_factory(CLAP_PLUGIN_FACTORY_ID);
        assert(factory);
        assert(factory->get_plugin_count(factory) == 1);
        const char *id = factory->get_plugin_descriptor(factory, 0)->id;
        assert(!strcmp(id, "org.voltmaster.routing-probe") || !strcmp(id, "org.voltmaster.instrument"));
        const float expected = !strcmp(id, "org.voltmaster.routing-probe") ? 1.0f / 64.0f : 0.0f;
        running_probe first = {.plugin = factory->create_plugin(factory, &host, id), .expected = expected};
        running_probe second = {.plugin = factory->create_plugin(factory, &host, id), .expected = expected};
        assert(first.plugin && second.plugin);
        start(&first);
        start(&second);
        for (int i = 0; i < 10; ++i) dismiss(first.plugin, attach(first.plugin, window.contentView));
        NSView *firstChild = attach(first.plugin, window.contentView);
        dismiss(second.plugin, attach(second.plugin, window.contentView));
        finish(&second);
        const unsigned count = atomic_load(&first.blocks);
        pump();
        assert(atomic_load(&first.blocks) > count && firstChild.superview == window.contentView && !firstChild.isHidden);
        dismiss(first.plugin, firstChild);
        finish(&first);
        entry->deinit();
        [window close];
        puts("PASS: 12 embedded editor cycles, verified Cocoa visibility and concurrent processing across two instances");
    }
    return 0;
}
