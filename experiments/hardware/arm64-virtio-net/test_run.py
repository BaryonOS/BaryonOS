"""Host counterexamples for the isolated fixture; not native evidence."""
import importlib.util
from pathlib import Path
import unittest
from unittest import mock

spec=importlib.util.spec_from_file_location('arm_net_fixture',Path(__file__).with_name('run.py'))
fixture=importlib.util.module_from_spec(spec);spec.loader.exec_module(fixture)
from net_test_peer import FrameDecoder, ProtocolError, framed

class FixtureTests(unittest.TestCase):
 def test_exact_emulator_version(self):
  fixture.verify_version('QEMU emulator version 10.2.1 (fixture)')
  for value in ('QEMU emulator version 10.2.0','QEMU emulator version 10.2.2','QEMU emulator version 10.2.10','garbage'):
   with self.assertRaises(ValueError):fixture.verify_version(value)

 def test_command_has_only_inherited_socket_and_fixed_endpoint(self):
  args=fixture.command('guest.bin',False,19,'/tmp/private/qmp.sock')
  self.assertEqual(args[args.index('-netdev')+1],'socket,id=net0,fd=19')
  self.assertIn('addr=07.0',args[args.index('-device')+1])
  self.assertEqual(args[args.index('-nic')+1],'none')
  for forbidden in ('connect=','listen=','hostfwd','tap,','user,','bridge,'):
   self.assertNotIn(forbidden,' '.join(args))
  self.assertNotIn('-netdev',fixture.command('guest.bin',True,dump=True))
  with self.assertRaises(ValueError):fixture.command('guest.bin',False)
 def test_all_fdt_constraints_and_psci_are_required(self):
  def get(node,key,hexadecimal):
   return 'hvc' if node=='/psci' else fixture.MAP[node,key]
  fixture.verify_map(get)
  for bad in fixture.MAP:
   with self.subTest(field=bad),self.assertRaises(ValueError):
    fixture.verify_map(lambda node,key,hexadecimal: 'wrong' if (node,key)==bad else get(node,key,hexadecimal))
  with self.assertRaises(ValueError):fixture.verify_map(lambda node,key,hexadecimal:'smc' if node=='/psci' else get(node,key,hexadecimal))
 def test_stream_framing_survives_fragmentation_and_coalescing(self):
  expected=[fixture.frame(60),fixture.frame(1514)]
  stream=b''.join(framed(p) for p in expected)
  decoder=FrameDecoder();actual=[]
  for value in stream:actual.extend(decoder.feed(bytes([value])))
  decoder.finish();self.assertEqual(actual,expected)
  self.assertEqual(FrameDecoder().feed(stream),expected)
 def test_bad_lengths_and_partial_records_fail(self):
  for size in (0,13,1515,0xffffffff):
   decoder=FrameDecoder()
   with self.assertRaises(ProtocolError):decoder.feed(size.to_bytes(4,'big'))
   with self.assertRaises(ProtocolError):decoder.feed(framed(fixture.frame(60)))
  for data in (b'\0',framed(fixture.frame(60))[:-1]):
   decoder=FrameDecoder();decoder.feed(data)
   with self.assertRaises(ProtocolError):decoder.finish()
 def test_exact_trace_and_all_packet_bytes_required(self):
  packets=[fixture.frame(n) for n in (60,1514,60)]
  fixture.verify(False,fixture.MARKERS,packets);fixture.verify(True,b'BOOT\nABSENT\n',[])
  for raw in (fixture.MARKERS[:-1],fixture.MARKERS+b'FAIL\n',fixture.MARKERS.replace(b'RESET\n',b'')):
   with self.assertRaises(ValueError):fixture.verify(False,raw,packets)
  for bad in (packets[:-1],packets+[packets[0]],[p[:-1] for p in packets], [fixture.frame(60,True),*packets[1:]]):
   with self.assertRaises(ValueError):fixture.verify(False,fixture.MARKERS,bad)
 def test_source_binding_includes_nested_backend_and_linker(self):
  paths=set(fixture.sources())
  for path in ('drivers/virtio-net/src/guest.rs','drivers/virtio-net/src/pci.rs','drivers/virtio-net/examples/arm64_net.rs','tools/net_test_peer.py','experiments/hardware/arm64-virtio-net/start.ld'):
   self.assertIn(fixture.ROOT/path,paths)

 def test_qmp_events_cannot_extend_absolute_deadline(self):
  connection=mock.Mock();reader=mock.Mock()
  reader.read.side_effect=lambda deadline: (fixture.remaining_timeout(deadline),{'event':'synthetic'})[1]
  with mock.patch.object(fixture.time,'monotonic',side_effect=[0,1,2,3]):
   with self.assertRaises(TimeoutError):fixture.qmp_request(connection,reader,3,'set_link',{'name':'net','up':False})
  self.assertEqual(reader.read.call_count,3)
  with self.assertRaises(ValueError):fixture.qmp_request(connection,reader,3,'human-monitor-command')
 def test_blocked_peer_has_remaining_deadline(self):
  peer=mock.Mock();peer.sendall.side_effect=TimeoutError('blocked')
  with mock.patch.object(fixture.time,'monotonic',return_value=9):
   with self.assertRaises(TimeoutError):fixture.peer_send(peer,fixture.frame(60),10)
  peer.settimeout.assert_called_once_with(1)
  peer.reset_mock()
  with mock.patch.object(fixture.time,'monotonic',return_value=10):
   with self.assertRaises(TimeoutError):fixture.peer_send(peer,fixture.frame(60),10)
  peer.sendall.assert_not_called()
 def test_cleanup_is_bounded_and_unreaped_pid_is_failure(self):
  process=mock.Mock();process.poll.return_value=None;process.pid=123
  process.wait.side_effect=fixture.subprocess.TimeoutExpired('qemu',2)
  with self.assertRaisesRegex(RuntimeError,'unreaped QEMU child PID 123'):fixture.reap(process)
  process.kill.assert_called_once_with();process.wait.assert_called_once_with(timeout=2)
  process.reset_mock();process.poll.return_value=0
  fixture.reap(process);process.kill.assert_not_called();process.wait.assert_not_called()

 def test_partial_json_drip_cannot_extend_deadline(self):
  connection=mock.Mock();connection.recv.return_value=b'{'
  reader=fixture.QmpReader(connection)
  with mock.patch.object(fixture.time,'monotonic',side_effect=[0,1,2,3]):
   with self.assertRaises(TimeoutError):reader.read(3)
  self.assertEqual(connection.recv.call_count,3)
 def test_qmp_line_budget_eof_and_buffered_records(self):
  connection=mock.Mock();reader=fixture.QmpReader(connection)
  reader.pending.extend(b'x'*65536)
  with self.assertRaisesRegex(ValueError,'line budget'):reader.read(float('inf'))
  reader.pending=bytearray(b'x'*65536+b'\n')
  with self.assertRaisesRegex(ValueError,'line budget'):reader.read(float('inf'))
  reader.pending.clear();connection.recv.return_value=b''
  with self.assertRaises(EOFError):reader.read(float('inf'))
  connection.recv.return_value=b'{"event":"synthetic"}\n{"return":{}}\n'
  self.assertEqual(reader.read(float('inf')),{'event':'synthetic'})
  self.assertEqual(reader.read(float('inf')),{'return':{}})
 def test_caller_closes_all_fds_after_reap_and_kill_failure(self):
  for failure in (fixture.subprocess.TimeoutExpired('qemu',2),OSError('kill failed')):
   process=mock.Mock();process.poll.return_value=None;process.pid=123
   if isinstance(failure,OSError):process.kill.side_effect=failure
   else:process.wait.side_effect=failure
   qmp=mock.Mock();peer=mock.Mock()
   with self.assertRaisesRegex(RuntimeError,'unreaped QEMU child PID 123'):
    fixture.cleanup(process,qmp,peer)
   qmp.close.assert_called_once_with();peer.close.assert_called_once_with();process.stdout.close.assert_called_once_with()

 def test_run_retains_captured_failure_trace_sources_and_no_pass(self):
  # Host-only caller fault injection; this does not assert native acceptance.
  import contextlib,io,json,tempfile
  from types import SimpleNamespace
  with tempfile.TemporaryDirectory() as temporary:
   build=Path(temporary);binary=build/'input.bin';binary.write_bytes(b'host-fixture')
   process=mock.Mock();process.poll.side_effect=[None,0]
   process.stdout.read.return_value=b'';process.wait.return_value=0
   peer=mock.Mock();child=mock.Mock();child.fileno.return_value=19
   selector=mock.MagicMock();selector.__enter__.return_value=selector
   selector.select.return_value=[(SimpleNamespace(data='uart'),1)]
   output=io.StringIO()
   with mock.patch.object(fixture,'BUILD',build),mock.patch.object(fixture.subprocess,'check_output',return_value='QEMU emulator version 10.2.1'),mock.patch.object(fixture.subprocess,'run'),mock.patch.object(fixture.subprocess,'Popen',return_value=process),mock.patch.object(fixture,'verify_map'),mock.patch.object(fixture.socket,'socketpair',return_value=(peer,child)),mock.patch.object(fixture.selectors,'DefaultSelector',return_value=selector),mock.patch.object(fixture.os,'read',return_value=b'BOOT\nABSENT\n'),mock.patch.object(fixture,'reap',side_effect=RuntimeError('unreaped QEMU child PID 123')),contextlib.redirect_stdout(output):
    with self.assertRaisesRegex(RuntimeError,'unreaped QEMU child PID 123'):fixture.run(binary,True)
   directories=list((build/'run').iterdir());self.assertEqual(len(directories),1);directory=directories[0]
   self.assertEqual((directory/'uart.log').read_bytes(),b'BOOT\nABSENT\n')
   self.assertEqual((directory/'packets.bin').read_bytes(),b'')
   self.assertEqual(json.loads((directory/'qmp.json').read_text()),[])
   self.assertEqual(json.loads((directory/'sources.json').read_text()),fixture.hashes(fixture.sources()))
   self.assertFalse((directory/'artifacts.json').exists());self.assertNotIn('PASS',output.getvalue())
   process.stdout.close.assert_called_once_with();self.assertTrue(peer.close.called);self.assertTrue(child.close.called)

if __name__=='__main__':unittest.main()
