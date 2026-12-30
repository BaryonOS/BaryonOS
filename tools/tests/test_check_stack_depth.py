import unittest

from tools import check_stack_depth as stack


def function(address, name, *lines):
    body = "".join(f"    {address + 1:x}:\t{line}\n" for line in lines)
    return f"{address:016x} <{name}>:\n{body}\n"


def call(address):
    return f"call   {address:x} <name>"


class StackDepthTest(unittest.TestCase):
    def depth(self, *functions):
        names, frames, calls, _ = stack.parse("".join(functions))
        depth, path, recursion = stack.deepest(frames, calls, set())
        return depth, [names[start] for start in path], recursion

    def test_the_deepest_path_is_the_sum_of_its_frames(self):
        found = self.depth(
            function(0x10, "start", "push   %rbx", "sub    $0x20,%rsp", call(0x20), call(0x30)),
            function(0x20, "small", "sub    $0x8,%rsp"),
            function(0x30, "large", "sub    $0x100,%rsp"),
        )
        self.assertEqual(found, (8 + 8 + 0x20 + 8 + 0x100, ["start", "large"], []))

    def test_a_probe_loop_counts_its_whole_range_once(self):
        for first in (["mov    %rsp,%r11", "sub    $0x8000,%r11"], ["lea    -0x8000(%rsp),%r11"]):
            found = self.depth(
                function(0x10, "f", *first, "sub    $0x1000,%rsp", "sub    $0xee8,%rsp")
            )
            self.assertEqual(found[0], 8 + 0x8000 + 0xEE8)

    def test_arithmetic_in_the_loop_register_is_no_frame(self):
        for value in ("0x8000", "0xfffffffffffe0000"):
            found = self.depth(function(0x10, "f", "mov    %rax,%r11", f"sub    ${value},%r11"))
            self.assertEqual(found[0], 8)

    def test_an_unrelated_instruction_breaks_a_probe_copy(self):
        body = function(0x10, "f", "mov    %rsp,%r11", "nop", "sub    $0x8000,%r11", "cmp    %r11,%rsp")
        with self.assertRaisesRegex(ValueError, "a stack loop of unknown size"):
            self.depth(body)

    def test_comments_do_not_change_frames_or_branch_targets(self):
        listing = function(0x10, "f", "pushf", "sub    $0x20,%rsp  # frame",
                           "nop # call   *%rax", "jne    20 <g>") + function(0x20, "g", "call   *%rax")
        _, frames, calls, indirect = stack.parse(listing)
        self.assertEqual((frames[0x10], calls[0x10], indirect), (48, {0x20}, 1))

    def test_a_loop_of_unknown_size_is_an_error(self):
        with self.assertRaisesRegex(ValueError, "f: a stack loop of unknown size"):
            self.depth(
                function(0x10, "f", "sub    $0x1000,%rsp", "cmp    %r11,%rsp", "sub    $0x8,%rsp")
            )

    def test_a_second_loop_needs_its_own_probe(self):
        probe = ("lea    -0x8000(%rsp),%r11", "sub    $0x1000,%rsp", "cmp    %r11,%rsp")
        self.assertEqual(self.depth(function(0x10, "f", *probe, *probe))[0], 8 + 2 * 0x8000)
        with self.assertRaisesRegex(ValueError, "a stack loop of unknown size"):
            self.depth(function(0x10, "f", *probe, "sub    $0x1000,%rsp", "cmp    %rax,%rsp"))

    def test_an_unknown_form_fails_only_its_own_process(self):
        good, lines = stack.check("app.elf", function(0x10, "f", "sub    %rax,%rsp"))
        self.assertFalse(good)
        self.assertIn("app.elf: f: ", lines[0])

    def test_pages_without_a_loop_all_count(self):
        found = self.depth(function(0x10, "f", *["sub    $0x1000,%rsp"] * 3))
        self.assertEqual(found[0], 8 + 0x3000)

    def test_the_alignment_of_a_call_with_stack_arguments_counts(self):
        found = self.depth(
            function(0x10, "f", "add    $0xfffffffffffffff8,%rsp", "push   $0x1", "add    $0x10,%rsp")
        )
        self.assertEqual(found[0], 8 + 8 + 8)

    def test_128_bytes_are_taken_by_adding_a_negative_number(self):
        found = self.depth(
            function(0x10, "f", "add    $0xffffffffffffff80,%rsp", "sub    $0xffffffffffffff80,%rsp")
        )
        self.assertEqual(found[0], 8 + 128)

    def test_a_tail_jump_counts_and_a_jump_inside_a_function_does_not(self):
        found = self.depth(
            function(0x10, "f", "jmp    14 <f+0x4>", "jne    20 <g>"),
            function(0x20, "g", "sub    $0x40,%rsp"),
        )
        self.assertEqual(found, (8 + 8 + 0x40, ["f", "g"], []))

    def test_a_cycle_does_not_hide_what_lies_below_it(self):
        found = self.depth(
            function(0x10, "a", "sub    $0x10,%rsp", call(0x20), call(0x40)),
            function(0x20, "b", "sub    $0x20,%rsp", call(0x10)),
            function(0x30, "start", call(0x20)),
            function(0x40, "deep", "sub    $0x400,%rsp"),
        )
        self.assertEqual(found[0], 8 + (8 + 0x10) + (8 + 0x20) + (8 + 0x400))
        self.assertEqual(sorted(found[2]), [0x10, 0x20])

    def test_a_function_that_calls_itself_is_named(self):
        loop = function(0x10, "f", "sub    $0x20,%rsp", "jmp    10 <f>")
        self.assertEqual(self.depth(loop)[2], [])
        recursive = function(0x10, "f", "sub    $0x20,%rsp", call(0x10))
        self.assertEqual(self.depth(recursive), (8 + 0x20, ["f"], [0x10]))
        self.assertIn("  recursive: f", stack.check("app.elf", recursive)[1])

    def test_an_unknown_change_of_the_stack_is_an_error(self):
        for line in (
            "lea    -0x20000(%rsp),%rsp",
            "sub    %rax,%rsp",
            "add    $0xfffffffffffe0000,%rsp",
            "add    $0xffffffffffffff7f,%rsp",
            "enter  $0x100,$0x0",
            "mov    %rax,%rsp",
            "mov    %eax,%esp",
            "mov    %ax,%sp",
            "mov    %al,%spl",
            "pop    %rsp",
        ):
            with self.subTest(line), self.assertRaisesRegex(ValueError, "in an unknown way"):
                self.depth(function(0x10, "f", line))
        with self.assertRaisesRegex(ValueError, "a stack loop of unknown size"):
            self.depth(function(0x10, "f", "sub    $0x1000,%rsp", "cmp    %rax,%rsp"))

    def test_giving_stack_back_is_no_frame_and_alignment_is(self):
        back = (
            "add    $0x18,%rsp",
            "lea    0x8(%rsp),%rsp",
            "lea    -0x28(%rbp),%rsp",
            "mov    %rbp,%rsp",
            "leave",
            "cmp    $0x8,%rsp",
        )
        self.assertEqual(self.depth(function(0x10, "f", *back))[0], 8)
        found = self.depth(function(0x10, "f", "and    $0xffffffffffffffc0,%rsp"))
        self.assertEqual(found[0], 8 + 63)

    def test_a_listing_that_cannot_be_read_is_refused(self):
        self.assertFalse(stack.check("app.elf", function(0x10, ".text", "sub    $0x20,%rsp"))[0])
        self.assertFalse(stack.check("app.elf", function(0x10, "f", "subq    $32, %rsp"))[0])

    def test_the_limit_and_the_calls_it_cannot_follow(self):
        def app(size):
            return function(0x10, "f", f"sub    ${size:#x},%rsp", "call   *%rax")

        good, lines = stack.check("app.elf", app(stack.LIMIT - 8))
        self.assertTrue(good)
        self.assertIn("1 indirect calls not counted", lines[0])
        good, lines = stack.check("app.elf", app(stack.LIMIT))
        self.assertFalse(good)
        self.assertIn("f", lines[1])

    def test_an_exception_must_match_and_an_elf_needs_names(self):
        self.assertFalse(stack.check("volume-service.elf", function(0x10, "f"))[0])
        self.assertFalse(stack.check("app.elf", "")[0])
        listing = function(0x10, "f", call(0x20)) + function(
            0x20, "<S>::check_admission::<D>", f"sub    ${stack.STACK:#x},%rsp"
        )
        self.assertTrue(stack.check("volume-service.elf", listing)[0])


if __name__ == "__main__":
    unittest.main()
