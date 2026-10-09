import { describe, expect, it } from 'vitest';
import { relayUrlPolicy } from '../src/api/relayUrls';

describe('D5 plaintext LAN address boundaries', () => {
    it.each([
        ['9.255.255.255', false], ['10.0.0.0', true], ['10.255.255.255', true], ['11.0.0.0', false],
        ['172.15.255.255', false], ['172.16.0.0', true], ['172.31.255.255', true], ['172.32.0.0', false],
        ['192.167.255.255', false], ['192.168.0.0', true], ['192.168.255.255', true], ['192.169.0.0', false],
        ['169.253.255.255', false], ['169.254.0.0', true], ['169.254.255.255', true], ['169.255.0.0', false],
        ['[fe7f:ffff:ffff:ffff:ffff:ffff:ffff:ffff]', false], ['[fe80::]', true],
        ['[febf:ffff:ffff:ffff:ffff:ffff:ffff:ffff]', true], ['[fec0::]', false],
        ['relay.lan', false], ['localhost', false], ['[fe80::1%25en0]', false], ['[fe80::1%en0]', false],
        ['100.64.0.0', false], ['100.127.255.255', false], ['[fc00::]', false],
        ['[fdff:ffff:ffff:ffff:ffff:ffff:ffff:ffff]', false], ['8.8.8.8', false], ['[2001:4860::8888]', false],
        ['192.0.2.1', false], ['198.51.100.1', false], ['203.0.113.1', false], ['[2001:db8::1]', false],
        ['127.0.0.1', false], ['[::1]', false], ['10.1', false], ['0x0a000001', false], ['167772161', false],
        ['010.0.0.1', false], ['[::ffff:10.0.0.1]', false],
    ])('%s plaintext allowed=%s', (host, allowed) => {
        expect(relayUrlPolicy(`ws://${host}:8080`)).toBe(allowed ? 'lan-plaintext' : 'invalid');
    });
    it.each(['', 'wss://', 'wss:///example.test', 'https://10.0.0.1', 'ws://u@10.0.0.1', 'ws://@10.0.0.1', 'ws://10.0.0.1?', 'ws://10.0.0.1#x', 'ws:///10.0.0.1'])('rejects invalid URL %s', url => {
        expect(relayUrlPolicy(url)).toBe('invalid');
    });
    it('keeps secure DNS and IP relays and accepts uppercase LAN URLs', () => {
        expect(relayUrlPolicy(' WSS://EXAMPLE.test:443/ ')).toBe('secure');
        expect(relayUrlPolicy('wss://192.168.1.1/path/')).toBe('secure');
        expect(relayUrlPolicy(' WS://[FE80::1]:80/ ')).toBe('lan-plaintext');
    });
});
