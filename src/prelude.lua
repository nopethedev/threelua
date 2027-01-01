-- ThreeLua runtime: threads, signals, services and helpers. Loaded before any game script.
local N = ...
local G = _G
local co_create, co_resume, co_yield, co_running, co_status, co_close =
	coroutine.create, coroutine.resume, coroutine.yield, coroutine.running, coroutine.status, coroutine.close
local traceback = debug.traceback
local raw_tostring, type, error, setmetatable, getmetatable, rawget, rawset, pairs, ipairs, next, select =
	tostring, type, error, setmetatable, getmetatable, rawget, rawset, pairs, ipairs, next, select
local pack, unpack, tmove, tsort, tconcat = table.pack, table.unpack, table.move, table.sort, table.concat
local floor, mtype = math.floor, math.type
local Runtime = {}

local current -- context of the script that is running right now
local now = 0.0

-- Whole floats print without ".0", as Roblox users expect.
local function tostring(v)
	if mtype(v) == "float" and v == floor(v) and v > -1e15 and v < 1e15 then
		return string.format("%d", v)
	end
	return raw_tostring(v)
end
G.tostring = tostring

---------------------------------------------------------------- threads
local idle = {}
local function call(fn, ...)
	fn(...)
end
local function worker()
	local me = co_running()
	while true do
		idle[#idle + 1] = me
		call(co_yield())
	end
end

local function run(ctx, co, ...)
	if ctx and ctx.dead then
		if co_status(co) == "suspended" then co_close(co) end
		return
	end
	if co_status(co) ~= "suspended" then return end
	local prev = current
	current = ctx
	local ok, err = co_resume(co, ...)
	current = prev
	if not ok then
		N.report(ctx and ctx.id, tostring(err), traceback(co))
	end
end
local function exec(ctx, fn, ...)
	if ctx and ctx.dead then return end
	local co = idle[#idle]
	if co then
		idle[#idle] = nil
	else
		co = co_create(worker)
		co_resume(co)
		idle[#idle] = nil
	end
	run(ctx, co, fn, ...)
end

-- Binary heap of sleeping threads ordered by wake time, then by when they went to sleep.
local heap, seq = {}, 0
local function before(a, b)
	return a.t < b.t or (a.t == b.t and a.seq < b.seq)
end
local function push(e)
	seq = seq + 1
	e.seq = seq
	local i = #heap + 1
	heap[i] = e
	while i > 1 do
		local p = i // 2
		if not before(heap[i], heap[p]) then break end
		heap[i], heap[p] = heap[p], heap[i]
		i = p
	end
end
local function pop()
	local top, last = heap[1], heap[#heap]
	heap[#heap] = nil
	if #heap > 0 then
		heap[1] = last
		local i = 1
		while true do
			local l, m = i * 2, i
			if heap[l] and before(heap[l], heap[m]) then m = l end
			if heap[l + 1] and before(heap[l + 1], heap[m]) then m = l + 1 end
			if m == i then break end
			heap[i], heap[m] = heap[m], heap[i]
			i = m
		end
	end
	return top
end

local deferred = {}
local task = {}
G.task = task
local function as_thread(f, who)
	if type(f) == "thread" then return f end
	if type(f) ~= "function" then
		error(who .. " expects a function, got " .. N.typeof(f), 3)
	end
	return co_create(f)
end
function task.wait(t)
	t = t or 0
	if type(t) ~= "number" then error("task.wait expects a number, got " .. N.typeof(t), 2) end
	local co, main = co_running()
	if main then error("cannot wait here", 2) end
	local start = now
	push({ t = now + (t > 0 and t or 0), co = co, ctx = current })
	co_yield()
	return now - start
end
function task.spawn(f, ...)
	local co = as_thread(f, "task.spawn")
	run(current, co, ...)
	return co
end
function task.defer(f, ...)
	local co = as_thread(f, "task.defer")
	deferred[#deferred + 1] = { co = co, ctx = current, args = pack(...) }
	return co
end
function task.delay(t, f, ...)
	if type(t) ~= "number" then error("task.delay expects a number of seconds first", 2) end
	local co = as_thread(f, "task.delay")
	push({ t = now + (t > 0 and t or 0), co = co, ctx = current, args = pack(...) })
	return co
end
function task.cancel(co)
	if type(co) ~= "thread" then error("task.cancel expects a thread", 2) end
	if co == co_running() then co_yield() end
	if co_status(co) == "suspended" then co_close(co) end
end
G.wait, G.delay = task.wait, task.delay
function G.spawn(f) return task.delay(0, f) end

local function flush_deferred()
	local rounds = 0
	while #deferred > 0 do
		rounds = rounds + 1
		if rounds > 80 then
			deferred = {}
			N.log("error", "task.defer re-entered itself too many times; stopped")
			return
		end
		local list = deferred
		deferred = {}
		for i = 1, #list do
			local d = list[i]
			run(d.ctx, d.co, unpack(d.args, 1, d.args.n))
		end
	end
end
Runtime.flush = flush_deferred

function Runtime.tick(t)
	now = t
	local due = {}
	while heap[1] and heap[1].t <= t do
		due[#due + 1] = pop()
	end
	for i = 1, #due do
		local e = due[i]
		if e.args then
			run(e.ctx, e.co, unpack(e.args, 1, e.args.n))
		else
			run(e.ctx, e.co)
		end
	end
	flush_deferred()
end

---------------------------------------------------------------- signals
local Connection = { __type = "Connection" }
Connection.__index = Connection
Connection.__tostring = function() return "Connection" end
function Connection:Disconnect()
	if not self.Connected then return end
	self.Connected = false
	local list = self.sig.conns
	for i = 1, #list do
		if list[i] == self then
			table.remove(list, i)
			break
		end
	end
	if self.ctx then self.ctx.conns[self] = nil end
end
Connection.disconnect = Connection.Disconnect

local Signal = { __type = "Signal" }
Signal.__index = Signal
Signal.__tostring = function(s) return "Signal " .. s.name end
local function new_signal(name)
	return setmetatable({ name = name, conns = {} }, Signal)
end
local function add_conn(self, c)
	c.sig, c.ctx, c.Connected = self, current, true
	setmetatable(c, Connection)
	self.conns[#self.conns + 1] = c
	if current then current.conns[c] = true end
	return c
end
function Signal:Connect(fn)
	if getmetatable(self) ~= Signal then error("use a colon: event:Connect(fn)", 2) end
	if type(fn) ~= "function" then error(self.name .. ":Connect expects a function, got " .. N.typeof(fn), 2) end
	local c = add_conn(self, { fn = fn })
	if self.replay then self.replay(c) end
	return c
end
Signal.connect = Signal.Connect
function Signal:Once(fn)
	if type(fn) ~= "function" then error(self.name .. ":Once expects a function", 2) end
	local c = add_conn(self, { fn = fn, once = true })
	if self.replay then self.replay(c) end
	return c
end
function Signal:Wait()
	add_conn(self, { co = co_running(), once = true })
	return co_yield()
end
local function deliver(c, ...)
	if c.once then c:Disconnect() end
	if c.co then run(c.ctx, c.co, ...) else exec(c.ctx, c.fn, ...) end
end
local function fire(sig, ...)
	local list = sig.conns
	local n = #list
	if n == 0 then return end
	if n == 1 then return deliver(list[1], ...) end
	local snap = tmove(list, 1, n, 1, {})
	for i = 1, n do
		if snap[i].Connected then deliver(snap[i], ...) end
	end
end

local inst_signals = {} -- [instance id] = { [name] = signal }
local function get_signal(id, name)
	local t = inst_signals[id]
	if not t then
		t = {}
		inst_signals[id] = t
		N.watch(id)
	end
	local s = t[name]
	if not s then
		s = new_signal(name)
		t[name] = s
		if name == "PlayerAdded" then
			-- Single-player: the player is already here, so tell each listener once.
			s.replay = function(c)
				local co = co_create(function()
					local p = G.Players.LocalPlayer
					if p and c.Connected then deliver(c, p) end
				end)
				deferred[#deferred + 1] = { co = co, ctx = c.ctx, args = { n = 0 } }
			end
		end
	end
	return s
end
Runtime.get_signal = get_signal
function Runtime.fire(id, name, ...)
	local t = inst_signals[id]
	local s = t and t[name]
	if s then fire(s, ...) end
end
function Runtime.drop(id)
	local t = inst_signals[id]
	if not t then return end
	inst_signals[id] = nil
	for _, s in pairs(t) do
		for _, c in ipairs(tmove(s.conns, 1, #s.conns, 1, {})) do c:Disconnect() end
	end
end

---------------------------------------------------------------- scripts and modules
local scripts, modules = {}, {}
function Runtime.start(id, inst, realm, fn)
	local ctx = { id = id, conns = {}, realm = realm, dead = false }
	scripts[id] = ctx
	exec(ctx, fn)
end
function Runtime.stop(id)
	local ctx = scripts[id]
	if not ctx then return end
	scripts[id] = nil
	ctx.dead = true
	local list = {}
	for c in pairs(ctx.conns) do list[#list + 1] = c end
	for _, c in ipairs(list) do c:Disconnect() end
end
function Runtime.end_scene()
	for id, m in pairs(modules) do
		if m.realm ~= "global" then modules[id] = nil end
	end
	local keep = {}
	for _, e in ipairs(heap) do
		if not (e.ctx and e.ctx.dead) then keep[#keep + 1] = e end
	end
	tsort(keep, before)
	heap = keep
end
-- What `for ... in x do` calls: lists and dictionaries loop directly, functions pass through.
function G.__iter(a, ...)
	if type(a) == "userdata" and N.typeof(a) == "Instance" then
		error("cannot loop over an Instance. Use `for _, child in object:GetChildren() do`", 2)
	end
	if type(a) ~= "table" then return a, ... end
	local mt = getmetatable(a)
	if mt and mt.__iter then return mt.__iter(a) end
	if mt and mt.__call then return a, ... end
	local i, n, k = 0, #a, nil
	return function()
		while i < n do
			i = i + 1
			if a[i] ~= nil then return i, a[i] end
		end
		local v
		repeat
			k, v = next(a, k)
		until k == nil or not (math.type(k) == "integer" and k >= 1 and k <= n)
		return k, v
	end
end

function G.require(m)
	if N.typeof(m) ~= "Instance" or not m:IsA("ModuleScript") then
		error("require expects a ModuleScript, got " .. N.typeof(m), 2)
	end
	local id = N.id(m)
	local e = modules[id]
	if e then
		if e.loading then error("modules require each other in a loop: " .. m:GetFullName(), 2) end
		return e.value
	end
	local fn, err = N.load(m)
	if not fn then error(err, 2) end
	e = { loading = true, realm = current and current.realm or "global" }
	modules[id] = e
	local ok, value = pcall(fn)
	if not ok then
		modules[id] = nil
		error(value, 0)
	end
	if value == nil then
		modules[id] = nil
		error(m:GetFullName() .. " must return a value", 2)
	end
	e.loading, e.value = nil, value
	return value
end

---------------------------------------------------------------- enums
local EnumItem = { __type = "EnumItem" }
EnumItem.__index = EnumItem
EnumItem.__tostring = function(e) return "Enum." .. rawget(e, "EnumType") .. "." .. rawget(e, "Name") end
local EnumType = {
	__index = function(t, k) error(raw_tostring(k) .. " is not a valid member of Enum." .. rawget(t, "__name"), 2) end,
	__tostring = function(t) return "Enum." .. rawget(t, "__name") end,
}
local enums_by_index = {}
local EnumRoot = {}
for ti, def in ipairs(N.enums) do
	local t, list = { __name = def.name }, {}
	for i, name in ipairs(def) do
		local item = setmetatable({ Name = name, Value = i - 1, EnumType = def.name, __e = (ti - 1) * 256 + i - 1 }, EnumItem)
		t[name] = item
		list[i] = item
	end
	t.GetEnumItems = function() return tmove(list, 1, #list, 1, {}) end
	EnumRoot[def.name] = setmetatable(t, EnumType)
	enums_by_index[ti] = list
end
G.Enum = setmetatable(EnumRoot, {
	__index = function(_, k) error("Enum." .. raw_tostring(k) .. " does not exist", 2) end,
})
Runtime.enums = enums_by_index

---------------------------------------------------------------- instance methods written in Lua
local M = N.methods
function M.WaitForChild(self, name, timeout)
	local c = self:FindFirstChild(name)
	if c then return c end
	local start, warned = now, false
	while true do
		task.wait()
		c = self:FindFirstChild(name)
		if c then return c end
		local t = now - start
		if timeout and t >= timeout then return nil end
		if not timeout and not warned and t > 5 then
			warned = true
			G.warn(`Still waiting for "{name}" in {self:GetFullName()}`)
		end
	end
end
function M.GetPropertyChangedSignal(self, prop)
	if not N.has_prop(self, prop) then error(`{prop} is not a property of {self.ClassName}`, 2) end
	return get_signal(N.id(self), "p:" .. N.canon(prop))
end
function M.GetAttributeChangedSignal(self, name)
	return get_signal(N.id(self), "a:" .. name)
end
function M.Fire(self, ...)
	fire(get_signal(N.id(self), "Event"), ...)
end

---------------------------------------------------------------- services
local function service(name, t)
	t = t or {}
	return setmetatable(t, {
		__type = name,
		__tostring = function() return name end,
		__index = function(_, k) error(`{k} is not a valid member of {name}`, 2) end,
	})
end
local Services = {}

local RunService = {
	Heartbeat = new_signal("Heartbeat"),
	Stepped = new_signal("Stepped"),
	RenderStepped = new_signal("RenderStepped"),
}
RunService.PreRender, RunService.PostSimulation, RunService.PreSimulation =
	RunService.RenderStepped, RunService.Heartbeat, RunService.Stepped
function RunService:IsStudio() return N.studio end
function RunService:IsRunning() return true end
function RunService:IsClient() return true end
function RunService:IsServer() return true end
Services.RunService = service("RunService", RunService)
function Runtime.run_service(name, ...)
	fire(RunService[name], ...)
	flush_deferred()
end

-- Input works with both Input.KeyDown("W") and Input:KeyDown("W").
local Input = {
	InputBegan = new_signal("InputBegan"),
	InputEnded = new_signal("InputEnded"),
	InputChanged = new_signal("InputChanged"),
}
local function input_fn(name)
	return function(a, b)
		if a == Input then a = b end
		return N.input_query(name, a)
	end
end
for _, n in ipairs({ "KeyDown", "KeyPressed", "KeyReleased", "MouseDown", "MousePressed", "MouseReleased" }) do
	Input[n] = input_fn(n)
end
Input.IsKeyDown = Input.KeyDown
function Input:IsMouseButtonPressed(t)
	return N.input_query("MouseDown", ({ MouseButton1 = 1, MouseButton2 = 2, MouseButton3 = 3 })[type(t) == "table" and t.Name or t])
end
function Input:GetMouseLocation() return N.input_get("MousePosition") end
function Input:GetMouseDelta() return N.input_get("MouseDelta") end
setmetatable(Input, {
	__type = "Input",
	__tostring = function() return "Input" end,
	__index = function(_, k)
		local ok, v = N.input_get(k)
		if ok == nil and v == "missing" then error(`{k} is not a valid member of Input`, 2) end
		return ok
	end,
	__newindex = function(_, k, v)
		if not N.input_set(k, v) then error(`Input.{k} cannot be set`, 2) end
	end,
})
Services.Input, Services.UserInputService = Input, Input
function Runtime.input(event, obj, processed)
	fire(Input[event], obj, processed)
end

local GameSettings = setmetatable({}, {
	__type = "GameSettings",
	__tostring = function() return "GameSettings" end,
	__index = function(_, k) return N.setting_get(k) end,
	__newindex = function(_, k, v) N.setting_set(k, v) end,
})
Services.GameSettings = GameSettings

local TweenInfo = { __type = "TweenInfo" }
TweenInfo.__index = TweenInfo
G.TweenInfo = {
	new = function(t, style, dir, rep, rev, delay)
		return setmetatable({
			Time = t or 1, EasingStyle = style or "Quad", EasingDirection = dir or "Out",
			RepeatCount = rep or 0, Reverses = rev or false, DelayTime = delay or 0,
		}, TweenInfo)
	end,
}
local Tween = { __type = "Tween" }
Tween.__index = function(t, k)
	if k == "PlaybackState" then return N.tween_state(t.__id) end
	return Tween[k]
end
local live = setmetatable({}, { __mode = "v" })
local playing = {}
function Tween:Play()
	playing[self.__id] = self
	N.tween_set(self.__id, "Play")
end
function Tween:Pause() N.tween_set(self.__id, "Pause") end
function Tween:Cancel() N.tween_set(self.__id, "Cancel") end
Tween.__gc = function(t) N.tween_drop(t.__id) end
function Runtime.tween_done(id, state)
	local t = live[id]
	playing[id] = nil
	if t then fire(t.Completed, state) end
end
local TweenService = {}
function TweenService:Create(obj, a, b, style, dir)
	if self ~= TweenService then error("use a colon: TweenService:Create(...)", 2) end
	if N.typeof(obj) ~= "Instance" then error("TweenService:Create expects an object first, got " .. N.typeof(obj), 2) end
	local info, goals
	if getmetatable(a) == TweenInfo then
		info, goals = a, b
	elseif getmetatable(b) == TweenInfo then
		info, goals = b, a
	else
		info, goals = G.TweenInfo.new(b or 1, style, dir), a
	end
	if type(goals) ~= "table" then error("TweenService:Create expects a table of goals, such as {Transparency = 1}", 2) end
	local id, err = N.tween_create(obj, goals, info.Time, info.EasingStyle, info.EasingDirection,
		info.RepeatCount, info.Reverses, info.DelayTime)
	if not id then error(err, 2) end
	local t = setmetatable({ __id = id, Instance = obj, TweenInfo = info, Completed = new_signal("Completed") }, Tween)
	live[id] = t
	return t
end
Services.TweenService = service("TweenService", TweenService)

local SaveService = {}
function SaveService:Set(key, value)
	local err = N.save_set(tostring(key), value)
	if err then error(err, 2) end
end
function SaveService:Get(key, default)
	local v = N.save_get(tostring(key))
	if v == nil then return default end
	return v
end
function SaveService:Delete(key) N.save_set(tostring(key), nil) end
Services.SaveService = service("SaveService", SaveService)

local SoundService = {}
function SoundService:Play(id, volume, speed) N.sound_shot(id, volume or 0.5, speed or 1) end
Services.SoundService = service("SoundService", SoundService)

local CollectionService = {}
function CollectionService:GetTagged(tag) return N.tagged(tag) end
function CollectionService:AddTag(o, tag) o:AddTag(tag) end
function CollectionService:RemoveTag(o, tag) o:RemoveTag(tag) end
function CollectionService:HasTag(o, tag) return o:HasTag(tag) end
function CollectionService:GetTags(o) return o:GetTags() end
Services.CollectionService = service("CollectionService", CollectionService)

local Debris = {}
function Debris:AddItem(obj, t)
	-- Runs outside the calling script, so the cleanup happens even if that script stops first.
	push({ t = now + (t or 10), co = co_create(function() obj:Destroy() end) })
end
Services.Debris = service("Debris", Debris)

local HttpService = {}
function HttpService:JSONEncode(v)
	local s, err = N.json_encode(v)
	if not s then error(err, 2) end
	return s
end
function HttpService:JSONDecode(s)
	local ok, v = N.json_decode(s)
	if not ok then error(v, 2) end
	return v
end
function HttpService:GenerateGUID()
	return (("xxxxxxxx-xxxx-4xxx-8xxx-xxxxxxxxxxxx"):gsub("x", function() return ("%x"):format(math.random(0, 15)) end))
end
Services.HttpService = service("HttpService", HttpService)

for k, v in pairs(Services) do G[k] = v end
Runtime.services = Services

---------------------------------------------------------------- globals
local function join(...)
	local t = pack(...)
	for i = 1, t.n do t[i] = tostring(t[i]) end
	return tconcat(t, " ")
end
function G.print(...) N.log("info", join(...), current and current.id) end
function G.warn(...) N.log("warn", join(...), current and current.id) end
G.typeof = N.typeof
G.time = function() return now end
G.tick = N.unix
G.shared = {}

function math.clamp(v, lo, hi)
	if lo > hi then error("math.clamp: min is larger than max", 2) end
	return v < lo and lo or v > hi and hi or v
end
function math.round(v) return v >= 0 and floor(v + 0.5) or -floor(-v + 0.5) end
function math.sign(v) return v > 0 and 1 or v < 0 and -1 or 0 end
function math.lerp(a, b, t) return a + (b - a) * t end
function math.map(v, a, b, c, d) return c + (v - a) * (d - c) / (b - a) end
math.noise = N.noise
function table.find(t, v, from)
	for i = from or 1, #t do
		if t[i] == v then return i end
	end
end
function table.clone(t)
	local r = {}
	for k, v in next, t do r[k] = v end
	return setmetatable(r, getmetatable(t))
end
function table.clear(t) for k in next, t do t[k] = nil end end
function table.create(n, v)
	local t = {}
	for i = 1, n do t[i] = v end
	return t
end
function table.freeze(t)
	return setmetatable({}, {
		__index = t, __len = function() return #t end, __pairs = function() return next, t, nil end,
		__newindex = function() error("this table is frozen", 2) end,
	})
end
function string.split(s, sep)
	sep = sep or ","
	local out = {}
	if sep == "" then
		for c in s:gmatch(utf8.charpattern) do out[#out + 1] = c end
		return out
	end
	local at = 1
	while true do
		local a, b = s:find(sep, at, true)
		if not a then break end
		out[#out + 1] = s:sub(at, a - 1)
		at = b + 1
	end
	out[#out + 1] = s:sub(at)
	return out
end
function string.trim(s) return (s:match("^%s*(.-)%s*$")) end
function string.startsWith(s, p) return s:sub(1, #p) == p end
function string.endsWith(s, p) return p == "" or s:sub(-#p) == p end

-- xorshift, so that the same seed gives the same numbers on every platform.
local Random = { __type = "Random" }
Random.__index = Random
function Random:raw()
	local x = self.s
	x = x ~ (x << 13)
	x = x ~ (x >> 7)
	x = x ~ (x << 17)
	self.s = x
	return (x >> 11) / (1 << 53)
end
function Random:NextNumber(a, b)
	a, b = a or 0, b or 1
	return a + (b - a) * self:raw()
end
function Random:NextInteger(a, b) return a + floor(self:raw() * (b - a + 1)) end
function Random:NextUnitVector()
	local z, a = self:raw() * 2 - 1, self:raw() * 2 * math.pi
	local r = (1 - z * z) ^ 0.5
	return G.Vector3.new(r * math.cos(a), r * math.sin(a), z)
end
G.Random = {
	new = function(seed)
		seed = floor(seed or math.random(1 << 40))
		local r = setmetatable({ s = (seed * 0x9E3779B97F4A7C15) ~ 0x2545F4914F6CDD1D }, Random)
		if r.s == 0 then r.s = 1 end
		r:raw()
		return r
	end,
}

local RaycastParams = { __type = "RaycastParams" }
G.RaycastParams = {
	new = function()
		return setmetatable({ FilterDescendantsInstances = {}, FilterType = G.Enum.RaycastFilterType.Exclude, HitTriggers = false }, RaycastParams)
	end,
}

---------------------------------------------------------------- sandbox
-- Games come from other people, so scripts get no access to files, processes or native code.
local safe_os = { clock = os.clock, time = os.time, date = os.date, difftime = os.difftime }
G.os = safe_os
G.debug = { traceback = function(...) return traceback(...) end }
G.io, G.package, G.dofile, G.loadfile, G.collectgarbage = nil, nil, nil, nil, nil
G.load = function(src, name, _, env)
	if type(src) ~= "string" then error("load expects text", 2) end
	return N.load_text(src, name or "load", env or G)
end
G.loadstring = G.load
string.dump = nil
getmetatable("").__metatable = "The metatable is locked"

return Runtime
